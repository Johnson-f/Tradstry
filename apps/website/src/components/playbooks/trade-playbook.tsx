import { Link } from '@tanstack/react-router'
import { BookOpen, ChevronDown } from 'lucide-react'
import { useId, useState } from 'react'
import { Toggles } from '@/components/trades/behavior-fields'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import {
  type Assignment,
  type Playbook,
  type Review,
  type RuleState,
  type Rule,
  type Score,
  type Selection,
  scoreLabel,
  selectedCards,
  selectionLabel,
  usePlaybook,
  usePlaybooks,
  useAssignmentPreview,
} from '@/lib/client/trades/playbooks'
import { Guidance } from './playbook-editor'

function groups(book: Playbook) {
  if (!book.ruleGroups?.length)
    return [
      { key: 'playbook', title: 'Playbook rules', entryRules: book.entryRules, exitRules: book.exitRules },
    ]
  return book.ruleGroups
    .map((group, index) => {
      const edge = book.selectedEdges?.find((e) => e.id === group.edgeId)
      return {
        key: String(index),
        title: group.tacticId
          ? (edge?.name ? edge.name + ' · ' : '') + group.name
          : group.edgeId
            ? group.name + ' · Shared edge rules'
            : 'Shared playbook rules',
        entryRules: book.entryRules.filter((r) => group.entryRuleIds.includes(r.id)),
        exitRules: book.exitRules.filter((r) => group.exitRuleIds.includes(r.id)),
      }
    })
    .filter((group) => group.entryRules.length + group.exitRules.length > 0)
}

export function TradePlaybook({
  workspaceId,
  tradeId,
  version,
  review,
  onChange,
  disabled,
}: {
  workspaceId: string
  tradeId: string
  version: number | null
  review?: Review | null
  onChange: (change: Assignment, previewVersion?: number | null) => Promise<boolean>
  disabled: boolean
}) {
  const catalog = usePlaybooks()
  const [open, setOpen] = useState(false)
  const [search, setSearch] = useState('')
  const [id, setId] = useState('')
  const [selections, setSelections] = useState<Selection[]>([])
  const [remove, setRemove] = useState(false)
  const current = review?.snapshot
  const definition = usePlaybook(id)
  const book = definition.data
  const active = book?.structure?.filter((e) => !e.archived && !e.label.archived) ?? []
  const chosen = active.filter((e) => selections.some((s) => s.edgeId === e.id))
  const available =
    !!book &&
    !book.archived &&
    (!book.structure?.length ||
      (selections.length > 0 &&
        selections.every((s) => {
          const edge = active.find((e) => e.id === s.edgeId)
          if (!edge) return false
          const tactics = edge.tactics.filter((t) => !t.archived && !t.label.archived)
          return (
            (!tactics.length || s.tacticIds.length > 0) &&
            s.tacticIds.every((id) => tactics.some((t) => t.id === id))
          )
        })))
  const unique = (ids: string[]) => [...new Set(ids)]
  const change: Assignment | null =
    remove && current
      ? { action: 'CLEAR', id: current.id }
      : available
        ? {
            action: 'APPLY',
            id: book.id,
            version: book.version,
            selections,
            edgeIds: book.structure?.length
              ? unique(chosen.map((e) => e.label.id))
              : book.edges.filter((l) => !l.archived).map((l) => l.id),
            entryTacticIds: book.structure?.length
              ? unique(
                  chosen.flatMap((e) =>
                    e.tactics
                      .filter((t) => selections.find((s) => s.edgeId === e.id)?.tacticIds.includes(t.id))
                      .map((t) => t.label.id),
                  ),
                )
              : book.entryTactics.filter((l) => !l.archived).map((l) => l.id),
          }
        : null
  const preview = useAssignmentPreview(workspaceId, tradeId, version, open ? change : null)
  const result = preview.data
  const options = catalog.data?.filter(
    (b) => !b.archived && b.name.toLowerCase().includes(search.trim().toLowerCase()),
  )
  function close() {
    setOpen(false)
    setId('')
    setSelections([])
    setRemove(false)
    setSearch('')
  }
  async function confirm() {
    if (!change || !result || preview.isFetching || preview.isError) return
    if (result.unchanged) {
      close()
      return
    }
    if (await onChange(change, result.annotationVersion)) close()
    else {
      void preview.refetch()
      void definition.refetch()
    }
  }
  return (
    <section className="space-y-3 rounded-xl border border-border/70 bg-muted/25 p-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex items-center gap-2 text-sm font-medium">
          <BookOpen className="size-4" aria-hidden />
          Playbook
        </h3>
        <Link
          className="text-xs text-muted-foreground hover:underline"
          to="/w/$workspaceId/playbooks"
          params={{ workspaceId }}
        >
          View library
        </Link>
      </div>
      {current && (
        <p className="break-words text-sm font-medium">
          {current.name}
          {selectionLabel(current) && ' · ' + selectionLabel(current)}
        </p>
      )}
      {!open && (
        <div className="flex gap-2">
          <Button
            type="button"
            variant="outline"
            disabled={disabled}
            onClick={() => {
              setOpen(true)
              setId(current?.id ?? '')
              setSelections(selectedCards(current))
            }}
          >
            {current ? 'Change' : 'Choose playbook'}
            <ChevronDown />
          </Button>
          {current && (
            <Button
              type="button"
              variant="ghost"
              disabled={disabled}
              onClick={() => {
                setOpen(true)
                setRemove(true)
              }}
            >
              Remove
            </Button>
          )}
        </div>
      )}
      {open && (
        <div className="space-y-4 rounded-xl border bg-background p-3 text-sm">
          {!remove && (
            <>
              {id ? (
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium">{book?.name ?? 'Loading playbook…'}</span>
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    disabled={disabled}
                    onClick={() => {
                      setId('')
                      setSelections([])
                    }}
                  >
                    Choose another playbook
                  </Button>
                </div>
              ) : (
                <>
                  <Input
                    autoFocus
                    aria-label="Search playbooks"
                    placeholder="Search playbooks…"
                    value={search}
                    onChange={(event) => setSearch(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === 'Enter') event.preventDefault()
                    }}
                  />
                  {catalog.isError ? (
                    <Button type="button" variant="outline" onClick={() => void catalog.refetch()}>
                      Retry loading playbooks
                    </Button>
                  ) : (
                    <div className="max-h-40 overflow-y-auto">
                      {options?.map((option) => (
                        <button
                          type="button"
                          key={option.id}
                          className="block w-full rounded-md px-2 py-2 text-left hover:bg-muted"
                          onClick={() => {
                            setId(option.id)
                            setSelections([])
                          }}
                        >
                          {option.name}
                        </button>
                      ))}
                      {catalog.isPending ? 'Loading…' : !options?.length ? 'No matching playbooks.' : null}
                    </div>
                  )}
                </>
              )}
              {id && (definition.isError || book?.archived) && (
                <p role="alert">This playbook is unavailable. Choose another.</p>
              )}
              {!!book?.structure?.length && (
                <fieldset disabled={disabled} className="space-y-2">
                  <legend className="mb-2 font-medium">Which edges and tactics did you use?</legend>
                  <p className="text-xs text-muted-foreground">
                    Select every tactic you used. Shared rules are included once.
                  </p>
                  {active.map((edge) => {
                    const selection = selections.find((s) => s.edgeId === edge.id)
                    const tactics = edge.tactics.filter((t) => !t.archived && !t.label.archived)
                    return (
                      <div key={edge.id} className="space-y-2 rounded-lg border p-3">
                        <label className="flex cursor-pointer items-center gap-2 font-medium">
                          <Checkbox
                            aria-label={'Use ' + edge.label.name}
                            checked={!!selection}
                            onCheckedChange={(checked) => {
                              setSelections((old) =>
                                checked
                                  ? [
                                      ...old,
                                      {
                                        edgeId: edge.id,
                                        tacticIds: tactics.length === 1 ? [tactics[0].id] : [],
                                      },
                                    ]
                                  : old.filter((s) => s.edgeId !== edge.id),
                              )
                            }}
                          />
                          {edge.label.name}
                        </label>
                        {selection && (
                          <div className="space-y-2 pl-6">
                            {tactics.map((tactic) => (
                              <label key={tactic.id} className="flex cursor-pointer items-center gap-2">
                                <Checkbox
                                  aria-label={'Use ' + tactic.label.name + ' under ' + edge.label.name}
                                  checked={selection.tacticIds.includes(tactic.id)}
                                  onCheckedChange={(checked) =>
                                    setSelections((old) =>
                                      old.map((s) =>
                                        s.edgeId === edge.id
                                          ? {
                                              ...s,
                                              tacticIds: checked
                                                ? [...s.tacticIds, tactic.id]
                                                : s.tacticIds.filter((id) => id !== tactic.id),
                                            }
                                          : s,
                                      ),
                                    )
                                  }
                                />
                                {tactic.label.name}
                              </label>
                            ))}
                            {!tactics.length && (
                              <p className="text-xs text-muted-foreground">Uses this edge’s shared rules.</p>
                            )}
                          </div>
                        )}
                      </div>
                    )
                  })}
                  {!active.length && (
                    <p role="alert">
                      This playbook has no available edges. Restore or add one in the library.
                    </p>
                  )}
                </fieldset>
              )}
              {book && !available && active.length > 0 && (
                <p className="text-xs text-muted-foreground">
                  Choose an edge and the entry tactics you used.
                </p>
              )}
            </>
          )}
          {(remove || available) && preview.isFetching && (
            <p className="text-muted-foreground">Loading checklist…</p>
          )}
          {(remove || available) && preview.isError && (
            <div role="alert" className="space-y-2">
              <p>
                {preview.error instanceof Error ? preview.error.message : 'Could not load this checklist.'}
              </p>
              <Button type="button" variant="outline" size="sm" onClick={() => void preview.refetch()}>
                Retry preview
              </Button>
            </div>
          )}
          {result && (remove || available) && !preview.isFetching && !preview.isError && (
            <div className="space-y-3">
              {result.unchanged ? (
                <p>Your saved checklist and answers will stay unchanged.</p>
              ) : (
                <>
                  {current && (
                    <p className="rounded-lg bg-muted p-3">
                      {remove ? 'Remove this playbook from the trade?' : 'Replace the current selection?'}{' '}
                      {result.answersToClear
                        ? result.answersToClear + ' saved answers will be cleared, including shared answers.'
                        : 'The trade will use the checklist shown below.'}
                    </p>
                  )}
                  {result.addedLabels.length > 0 && (
                    <p>Add labels: {result.addedLabels.map((l) => l.name).join(', ')}</p>
                  )}
                  {result.removedLabels.length > 0 && (
                    <p>
                      Remove labels from the previous selection:{' '}
                      {result.removedLabels.map((l) => l.name).join(', ')}
                    </p>
                  )}
                  {result.retainedLegacyLabels.length > 0 && (
                    <p className="text-muted-foreground">
                      Keep existing labels: {result.retainedLegacyLabels.map((l) => l.name).join(', ')}
                    </p>
                  )}
                  {result.snapshot && (
                    <>
                      <Guidance book={result.snapshot} collapsible />
                      {groups(result.snapshot).map((group) => (
                        <section key={group.key} className="space-y-1.5 rounded-lg border p-3">
                          <h4 className="font-medium">{group.title}</h4>
                          {(['entryRules', 'exitRules'] as const).map(
                            (section) =>
                              group[section].length > 0 && (
                                <div key={section}>
                                  <p className="text-xs text-muted-foreground">
                                    {section === 'entryRules' ? 'Entry Rule' : 'Exit Rule'}
                                  </p>
                                  <ol className="list-decimal space-y-1 pl-5">
                                    {group[section].map((rule) => (
                                      <li key={rule.id} className="break-words">
                                        {rule.text}
                                      </li>
                                    ))}
                                  </ol>
                                </div>
                              ),
                          )}
                        </section>
                      ))}
                    </>
                  )}
                </>
              )}
            </div>
          )}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" disabled={disabled} onClick={close}>
              Cancel
            </Button>
            {(remove || available) && (
              <Button
                type="button"
                disabled={disabled || preview.isFetching || preview.isError || !result}
                onClick={() => void confirm()}
              >
                {result?.unchanged
                  ? 'Keep selection'
                  : remove
                    ? 'Remove playbook'
                    : current
                      ? 'Replace selection'
                      : 'Apply playbook'}
              </Button>
            )}
          </div>
        </div>
      )}
    </section>
  )
}

const choices: Array<{ value: RuleState; label: string }> = [
  { value: 'FOLLOWED', label: 'Followed' },
  { value: 'BROKEN', label: 'Broken' },
  { value: 'NOT_APPLICABLE', label: 'Not applicable' },
]
function score(rules: Rule[], answers: Review['answers']): Score {
  const states = rules.map((rule) => answers.find((a) => a.ruleId === rule.id)?.state)
  return {
    followed: states.filter((s) => s === 'FOLLOWED').length,
    broken: states.filter((s) => s === 'BROKEN').length,
    notApplicable: states.filter((s) => s === 'NOT_APPLICABLE').length,
    pending: states.filter((s) => !s).length,
  }
}

export function Checklist({ review, change }: { review: Review; change: (value: Review) => void }) {
  const { snapshot, answers } = review
  const prefix = useId()
  function choose(ruleId: string, state: RuleState | null) {
    const next = answers.filter((a) => a.ruleId !== ruleId)
    if (state) next.push({ ruleId, state })
    change({
      ...review,
      answers: next,
      entry: score(snapshot.entryRules, next),
      exit: score(snapshot.exitRules, next),
      overall: score([...snapshot.entryRules, ...snapshot.exitRules], next),
    })
  }
  return (
    <section className="space-y-4 border-b pb-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex min-w-0 items-center gap-2 font-semibold [overflow-wrap:anywhere]">
          <BookOpen className="size-4 shrink-0 text-muted-foreground" aria-hidden />
          {snapshot.name}
        </h3>
        <span className="rounded-md bg-muted px-2 py-1 text-xs font-medium tabular-nums" aria-live="polite">
          Overall · {scoreLabel(review.overall)}
        </span>
      </div>
      <Guidance book={snapshot} collapsible />
      {groups(snapshot).map((group) => (
        <section key={group.key} className="space-y-3 rounded-lg border p-3">
          <h4 className="text-sm font-semibold">{group.title}</h4>
          {(['entryRules', 'exitRules'] as const).map(
            (section) =>
              group[section].length > 0 && (
                <section key={section}>
                  <div className="flex justify-between text-sm font-medium">
                    <h5>{section === 'entryRules' ? 'Entry Rule' : 'Exit Rule'}</h5>
                    <span className="text-muted-foreground tabular-nums">
                      {scoreLabel(score(group[section], answers))}
                    </span>
                  </div>
                  {group[section].map((rule, index) => (
                    <div
                      key={rule.id}
                      className="flex flex-wrap items-center justify-between gap-3 border-b border-border/50 py-3 last:border-0"
                    >
                      <p id={prefix + rule.id} className="min-w-0 flex-1 text-sm leading-relaxed">
                        {index + 1}. {rule.text}
                      </p>
                      <Toggles
                        labelledBy={prefix + rule.id}
                        options={choices}
                        value={answers.find((a) => a.ruleId === rule.id)?.state ?? null}
                        onChange={(state) => choose(rule.id, state)}
                      />
                    </div>
                  ))}
                </section>
              ),
          )}
        </section>
      ))}
      <p className="text-xs text-muted-foreground">Select again to clear. “Not applicable” skips the rule.</p>
    </section>
  )
}
