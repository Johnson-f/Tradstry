import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { GraphQLRequestError } from '@/lib/client/api'
import { graphql } from '@/lib/client/backend'
import { type NoteDocument, noteKey } from './note-document'
import type { Decimal, LabelRef } from './trades-model'
import { LABEL_REF, PLAYBOOK_FIELDS, TRADES_KEY } from './trades'

export interface PlaybookRef {
  variation?: { id: string; name: string } | null
  id: string
  name: string
  version: number
  archived: boolean
}
export interface Rule {
  id: string
  text: string
}
export interface Variation {
  id: string
  name: string
  position: number
  archived: boolean
  edges: LabelRef[]
  entryTactics: LabelRef[]
  entryRules: Rule[]
  exitRules: Rule[]
  create?: boolean
}
export interface Playbook extends PlaybookRef {
  variations?: Variation[]
  formatVersion?: number
  sharedEntryRuleIds?: string[]
  sharedExitRuleIds?: string[]
  edges: LabelRef[]
  entryTactics: LabelRef[]
  entryRules: Rule[]
  exitRules: Rule[]
  notes: NoteDocument
}
export type RuleState = 'FOLLOWED' | 'BROKEN' | 'NOT_APPLICABLE'
export interface Answer {
  ruleId: string
  state: RuleState
}
export interface Score {
  followed: number
  broken: number
  pending: number
  notApplicable: number
}
export interface Review {
  snapshot: Playbook
  answers: Answer[]
  entry: Score
  exit: Score
  overall: Score
}
export interface VariationStats {
  variationId: string | null
  name: string
  archived: boolean
  performance: {
    closed: number
    wins: number
    losses: number
    breakeven: number
    net: Decimal
    winRate: Decimal | null
    averageNet: Decimal | null
  }
  entry: Score
  exit: Score
  overall: Score
  entryTrades: number
  exitTrades: number
  overallTrades: number
}
export interface PlaybookStats extends Omit<Review, 'answers' | 'snapshot'> {
  playbookId: string
  variations: VariationStats[]
  closed: number
  wins: number
  losses: number
  breakeven: number
  net: Decimal
  winRate: Decimal | null
  entryTrades: number
  exitTrades: number
  overallTrades: number
}
export type Assignment =
  | { action: 'CLEAR'; id: string }
  | { action: 'APPLY'; id: string; version: number; edgeIds: string[]; entryTacticIds: string[]; variationId?: string }

const REF = 'id name version archived variation { id name }'
const FIELDS = PLAYBOOK_FIELDS
const SCORE = 'followed broken pending notApplicable'
const SCORES = `entry { ${SCORE} } exit { ${SCORE} } overall { ${SCORE} }`

export function usePlaybooks() {
  return useQuery({
    queryKey: [...TRADES_KEY, 'playbooks'],
    queryFn: async () =>
      (await graphql<{ playbooks: PlaybookRef[] }>(`query Playbooks { playbooks(includeArchived: true) { ${REF} } }`))
        .playbooks,
  })
}

export function usePlaybookStats(workspaceId: string) {
  return useQuery({
    queryKey: [...TRADES_KEY, workspaceId, 'playbook-stats'],
    queryFn: async () =>
      (
        await graphql<{ playbookStats: PlaybookStats[] }>(
          `query PlaybookStats($w: ID!) { playbookStats(workspaceId: $w) {
        playbookId closed net wins losses breakeven winRate entryTrades exitTrades overallTrades ${SCORES}
        variations{variationId name archived performance{closed wins losses breakeven net winRate averageNet} ${SCORES} entryTrades exitTrades overallTrades}
      } }`,
          { w: workspaceId },
        )
      ).playbookStats,
  })
}

async function load(id: string) {
  return (await graphql<{ playbook: Playbook }>(`query Playbook($id: ID!) { playbook(id: $id) { ${FIELDS} } }`, { id }))
    .playbook
}

const bookKey = (id: string) => [...TRADES_KEY, 'playbooks', id]
export function usePlaybook(id: string) {
  return useQuery({ queryKey: bookKey(id), queryFn: () => load(id), enabled: !!id })
}

export function definition(book: Playbook) {
  const clean = ({ id, text }: Rule) => ({ id, text: text.trim() })
  return {
    name: book.name.trim(),
    edgeIds: book.edges.map((l) => l.id).sort(),
    entryTacticIds: book.entryTactics.map((l) => l.id).sort(),
    entryRules: book.entryRules.map(clean),
    exitRules: book.exitRules.map(clean),
    notes: book.notes,
    ...(book.variations
      ? {
          variations: book.variations.map((v, position) => ({
            id: v.id,
            create: !!v.create,
            name: v.name.trim(),
            position,
            archived: v.archived,
            edgeIds: v.edges.map((l) => l.id).sort(),
            entryTacticIds: v.entryTactics.map((l) => l.id).sort(),
            entryRules: v.entryRules.map(clean),
            exitRules: v.exitRules.map(clean),
          })),
        }
      : {}),
  }
}

export function definitionKey(book: Playbook) {
  const value = definition(book)
  return JSON.stringify({
    ...value,
    variations: value.variations?.map((v) => ({ ...v, create: undefined })) ?? [],
    notes: noteKey(book.notes),
  })
}

async function write({ book, archive }: { book: Playbook; archive?: boolean }) {
  const { id, version } = book
  const variables = { id, v: version, input: definition(book), archive }
  const operation =
    archive !== undefined
      ? '($id: ID!, $v: Int!, $archive: Boolean!) { saved: setPlaybookArchived(id: $id, expectedVersion: $v, archived: $archive)'
      : version
        ? '($id: ID!, $v: Int!, $input: PlaybookInput!) { saved: updatePlaybook(id: $id, expectedVersion: $v, input: $input)'
        : '($id: ID!, $input: PlaybookInput!) { saved: createPlaybook(id: $id, input: $input)'
  try {
    return (await graphql<{ saved: Playbook }>(`mutation SavePlaybook${operation} { ${FIELDS} } }`, variables)).saved
  } catch (error) {
    if (
      error instanceof GraphQLRequestError &&
      error.code &&
      error.code !== 'CONFLICT' &&
      !error.code.startsWith('HTTP_')
    )
      throw error
    // A dropped response can hide a committed write. Never advance the expected version on retry.
    const fresh = await load(id).catch((readError) => {
      if (readError instanceof GraphQLRequestError && readError.code === 'NOT_FOUND' && !version) throw error
      throw new Error('Unable to confirm the saved playbook.')
    })
    if (
      fresh.version === version + 1 &&
      (archive !== undefined ? fresh.archived === archive : definitionKey(fresh) === definitionKey(book))
    )
      return fresh
    if (fresh.version !== version)
      throw new GraphQLRequestError('This playbook changed. Reload before saving.', 'CONFLICT')
    throw error
  }
}

export function useWritePlaybook() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: write,
    onError: (error, { book }) => {
      if (error instanceof GraphQLRequestError && error.code === 'CONFLICT') {
        void client.invalidateQueries({ queryKey: bookKey(book.id) })
      }
    },
    onSuccess: (saved) => {
      client.setQueryData(bookKey(saved.id), saved)
      void client.invalidateQueries({ queryKey: TRADES_KEY })
    },
  })
}

export interface AssignmentPreview {
  snapshot: Playbook | null
  addedLabels: LabelRef[]
  removedLabels: LabelRef[]
  retainedLegacyLabels: LabelRef[]
  answersToClear: number
  unchanged: boolean
  annotationVersion: number | null
  definitionVersion: number | null
}
export function useAssignmentPreview(
  workspaceId: string,
  tradeId: string,
  version: number | null,
  change: Assignment | null,
) {
  return useQuery({
    queryKey: [...TRADES_KEY, workspaceId, tradeId, 'assignment-preview', version, change],
    enabled: !!change,
    queryFn: async () =>
      (
        await graphql<{ playbookAssignmentPreview: AssignmentPreview }>(
          `query Preview($w:ID!,$t:ID!,$v:Int,$c:PlaybookChange!){
        playbookAssignmentPreview(workspaceId:$w,tradeId:$t,expectedVersion:$v,change:$c){
          snapshot{${PLAYBOOK_FIELDS}} addedLabels{${LABEL_REF}} removedLabels{${LABEL_REF}}
          retainedLegacyLabels{${LABEL_REF}} answersToClear unchanged annotationVersion definitionVersion
        }
      }`,
          { w: workspaceId, t: tradeId, v: version, c: change },
        )
      ).playbookAssignmentPreview,
  })
}

export function scoreLabel(score: Score) {
  if (score.pending) return `${score.pending} pending`
  const count = score.followed + score.broken
  return count ? `${score.followed}/${count} · ${Math.round((100 * score.followed) / count)}%` : '—'
}
