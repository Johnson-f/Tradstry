import { Check, ListChecks, LoaderCircle, PencilLine, Shield, SlidersHorizontal, Tags } from 'lucide-react'
import { Link, useBlocker } from '@tanstack/react-router'
import { useEffect, useEffectEvent, useId, useLayoutEffect, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog'
import { GraphQLRequestError } from '@/lib/client/api'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { PlanLink } from '@/components/plans/plan-link'
import { Checklist, TradePlaybook } from '@/components/playbooks/trade-playbook'
import { type Assignment, scoreLabel, selectedCards, selectionKey } from '@/lib/client/trades/playbooks'
import { MarketField } from '@/components/trades/behavior-fields'
import { FormField, MoneyInput } from '@/components/trades/instrument-fields'
import { LabelDot, LabelMultiSelect } from '@/components/trades/label-picker'
import { ManageLabelsDialog } from '@/components/trades/manage-labels-dialog'
import { TradeNoteEditor } from '@/components/trades/trade-note-editor'
import { noteDocumentError, noteKey, PENDING_IMAGE_MESSAGE } from '@/lib/client/trades/note-document'
import { useJournalLabels } from '@/lib/client/trades/labels'
import { type SuggestedStop, type TradeFill, useSaveAnnotation } from '@/lib/client/trades/trades'
import {
  type AnnotationDraft,
  type LabelRef,
  type TradeAnnotation,
  type TradeSummary,
  annotationDraft,
  annotationInput,
  behaviorChips,
  money,
  previewR,
  price,
  quantity,
  rMultiple,
  riskDollars,
  tradeErrorMessage,
} from '@/lib/client/trades/trades-model'
import { formatDate, formatDateTime } from '@/lib/format'

const ORDER_TYPE: Record<string, string> = {
  stop: 'stop',
  stoplimit: 'stop-limit',
  trailingstop: 'trailing stop',
  stoploss: 'stop-loss',
}

function orderTypeLabel(type: string): string {
  return ORDER_TYPE[type.toLowerCase().replace(/[\s_-]/g, '')] ?? type.toLowerCase()
}

function DetailTab({ value, disabled, children }: { value: string; disabled: boolean; children: React.ReactNode }) {
  return (
    <TabsContent value={value} className="flex min-h-0 flex-auto flex-col hidden:hidden">
      <ScrollArea className="flex min-h-0 flex-col overflow-hidden [&>[data-slot=scroll-area-viewport]]:overscroll-contain">
        <fieldset disabled={disabled} className="min-w-0 space-y-5 px-4 py-5 sm:px-6">
          {children}
        </fieldset>
      </ScrollArea>
    </TabsContent>
  )
}

function LabelChips({ labels, prefix }: { labels: LabelRef[]; prefix?: string }) {
  return labels.map((label) => (
    <span
      key={label.id}
      className="inline-flex h-6 items-center gap-1.5 rounded-md bg-muted/70 px-2 text-xs text-foreground dark:bg-white/8"
    >
      <LabelDot color={label.color} />
      {prefix && <span className="text-muted-foreground">{prefix}</span>}
      {label.name}
    </span>
  ))
}

const AUTOSAVE_DELAY_MS = 800

function draftKey(draft: AnnotationDraft): string {
  return JSON.stringify({ ...draft, notes: noteKey(draft.notes) })
}

function unknownOutcome(error: unknown) {
  return !(error instanceof GraphQLRequestError) || !error.code || error.code.startsWith('HTTP_')
}

// Compare submitted data only. SQL can reorder labels, answer keys and note properties.
function reviewKey(draft: AnnotationDraft) {
  const result = annotationInput(draft)
  if (!result.ok) return null
  const normalized = {
    ...result.input,
    notes: noteKey(draft.notes),
    edgeIds: [...draft.edgeIds].sort(),
    entryTacticIds: [...draft.entryTacticIds].sort(),
    tagIds: [...draft.tagIds].sort(),
    mistakeIds: [...draft.mistakeIds].sort(),
    playbookChange: draft.review && [
      draft.review.snapshot.id,
      draft.review.snapshot.version,
      selectionKey(draft.review.snapshot.selections),
      draft.review.answers.map((a) => a.ruleId + a.state).sort(),
    ],
  }
  return JSON.stringify(normalized)
}

interface EditorProps {
  workspaceId: string
  trade: TradeSummary
  fills: TradeFill[]
  suggestedStop: SuggestedStop | null
  context?: React.ReactNode
  onFlushChange: (flush: (() => Promise<boolean>) | null) => void
  reloadAnnotation: () => Promise<TradeAnnotation | null>
}

/**
 * The trader's context on a trade: notes, edges, entry tactics, tags, mistakes
 * and the initial risk. Changes save on their own; key it by trade.
 */
export function AnnotationEditor({
  workspaceId,
  trade,
  fills,
  suggestedStop,
  context,
  onFlushChange,
  reloadAnnotation,
}: EditorProps) {
  const id = useId()
  const annotation: TradeAnnotation | null = trade.annotation
  const [detailsOpen, setDetailsOpen] = useState(false)
  const [section, setSection] = useState('labels')
  const [assigning, setAssigning] = useState(false)
  const changing = useRef(false)
  const reviewTab = useRef<HTMLButtonElement>(null)
  const labelsTab = useRef<HTMLButtonElement>(null)
  const save = useSaveAnnotation(workspaceId, trade.id)
  const [draft, setDraft] = useState<AnnotationDraft>(() => annotationDraft(annotation))
  const [initialNotes, setInitialNotes] = useState(() => draft.notes)
  const [editorRevision, setEditorRevision] = useState(0)
  const [base, setBase] = useState(() => ({
    key: draftKey(draft),
    id: annotation?.id ?? null,
    version: annotation?.version ?? null,
    savedAt: annotation?.updatedAt ?? null,
  }))
  const [problem, setProblem] = useState<string | null>(null)
  const [editorProblem, setEditorProblem] = useState<string | null>(null)
  const [failedKey, setFailedKey] = useState<string | null>(null)
  const [reloading, setReloading] = useState(false)
  const [remoteChanged, setRemoteChanged] = useState(false)
  const catalog = useJournalLabels()
  const saved = annotationDraft(annotation)
  const key = draftKey(draft)
  const dirty = key !== base.key
  const input = annotationInput(draft)
  const invalid =
    (annotation?.playbook && !annotation.playbookReview ? 'Reload to open the saved checklist.' : null) ??
    editorProblem ??
    noteDocumentError(draft.notes) ??
    (input.ok ? null : input.message)
  const saveConflict = save.error instanceof GraphQLRequestError && save.error.code === 'CONFLICT'
  // Another device saved a newer version: stop autosaving over it until it is loaded.
  const conflict = saveConflict || remoteChanged
  const risk = riskDollars(trade, draft)
  const r = previewR(trade.net, risk)
  const savedLabels: LabelRef[] = annotation
    ? [...annotation.edges, ...annotation.entryTactics, ...annotation.tags, ...annotation.mistakes]
    : []
  const chosen = (ids: string[]) => savedLabels.filter((label) => ids.includes(label.id))

  const latest = useRef({ draft, key, base, invalid, conflict })
  useLayoutEffect(() => {
    latest.current = { draft, key, base, invalid, conflict }
  })
  const pending = useRef<Promise<boolean> | null>(null)
  const imageFlushRef = useRef<(() => Promise<boolean>) | null>(null)
  const persist = useRef<() => Promise<boolean>>(() => Promise.resolve(true))

  const set = (change: Partial<AnnotationDraft>) => {
    const next = { ...latest.current.draft, ...change }
    latest.current.draft = next
    latest.current.key = draftKey(next)
    setDraft(next)
  }

  useEffect(() => {
    persist.current = () => {
      if (pending.current) return pending.current
      // One request at a time. Keep edits made during the request and save
      // them next, using the version returned by the preceding write.
      pending.current = Promise.resolve()
        .then(async () => {
          while (latest.current.key !== latest.current.base.key) {
            const current = latest.current
            const nextInput = annotationInput(current.draft)
            const documentError = noteDocumentError(current.draft.notes)
            if (current.conflict || (current.invalid && current.invalid !== PENDING_IMAGE_MESSAGE)) return false
            if (documentError === PENDING_IMAGE_MESSAGE) {
              if (
                !(await imageFlushRef.current?.()) ||
                noteDocumentError(latest.current.draft.notes) === PENDING_IMAGE_MESSAGE
              )
                return false
              continue
            }
            if (documentError || !nextInput.ok) return false
            const sentKey = current.key
            setFailedKey(null)
            try {
              const sent = current.draft
              let result: TradeAnnotation
              try {
                result = await save.mutateAsync({ version: current.base.version, input: nextInput.input })
              } catch (error) {
                if (!sent.review || !unknownOutcome(error)) throw error
                const fresh = await reloadAnnotation()
                if (
                  !fresh ||
                  fresh.id !== current.base.id ||
                  fresh.version !== (current.base.version ?? 0) + 1 ||
                  reviewKey(annotationDraft(fresh)) !== reviewKey(sent)
                )
                  throw error
                result = fresh
                save.reset()
              }
              const nextBase = { id: result.id, key: sentKey, version: result.version, savedAt: result.updatedAt }
              latest.current.base = nextBase
              setBase(nextBase)
            } catch (error) {
              // An unsaved image can be discarded while an older draft is in flight.
              if (
                error instanceof GraphQLRequestError &&
                error.code === 'INVALID_NOTE_IMAGE' &&
                sentKey !== latest.current.key
              )
                continue
              latest.current.conflict = error instanceof GraphQLRequestError && error.code === 'CONFLICT'
              setFailedKey(latest.current.key)
              return false
            }
          }
          return true
        })
        .finally(() => {
          pending.current = null
        })
      return pending.current
    }
  })

  useEffect(() => {
    if (!dirty || invalid || conflict || save.isPending || key === failedKey) return
    const timer = setTimeout(() => {
      void persist.current()
    }, AUTOSAVE_DELAY_MS)
    return () => clearTimeout(timer)
  }, [key, dirty, invalid, conflict, save.isPending, failedKey])

  useEffect(() => {
    onFlushChange(() => (changing.current ? Promise.resolve(false) : persist.current()))
    return () => {
      onFlushChange(null)
      void persist.current()
    }
  }, [onFlushChange])

  useBlocker({
    shouldBlockFn: async () => reloading || changing.current || !(await persist.current()),
    enableBeforeUnload: dirty || save.isPending || reloading || assigning,
  })

  const applyAnnotation = (fresh: TradeAnnotation | null) => {
    const next = annotationDraft(fresh)
    const nextBase = {
      id: fresh?.id ?? null,
      key: draftKey(next),
      version: fresh?.version ?? null,
      savedAt: fresh?.updatedAt ?? null,
    }
    latest.current.draft = next
    latest.current.key = nextBase.key
    latest.current.base = nextBase
    latest.current.conflict = false
    setDraft(next)
    setInitialNotes(next.notes)
    setEditorRevision((revision) => revision + 1)
    setBase(nextBase)
    setFailedKey(null)
    setEditorProblem(null)
    setProblem(null)
    setRemoteChanged(false)
    save.reset()
  }

  // Live updates refetch the trade when another device saves this entry. With
  // no local edits, show theirs at once; otherwise offer it instead of
  // overwriting either side. An older version arriving late is ignored.
  const remoteVersion = annotation?.version ?? null
  const onSavedVersion = useEffectEvent(() => {
    if (remoteVersion === null || remoteVersion <= (base.version ?? 0) || pending.current || reloading || assigning)
      return
    if (latest.current.key === latest.current.base.key) applyAnnotation(annotation)
    else setRemoteChanged(true)
  })
  useEffect(() => onSavedVersion(), [remoteVersion, base.version, assigning])

  const reload = async () => {
    setReloading(true)
    try {
      applyAnnotation(await reloadAnnotation())
    } catch {
      setProblem('Could not load the latest note. Your changes are still here. Try loading it again.')
    } finally {
      setReloading(false)
    }
  }

  const assign = async (change: Assignment, previewVersion?: number | null) => {
    if (changing.current || conflict || reloading) return false
    changing.current = true
    setAssigning(true)
    setProblem(null)
    try {
      if (!(await persist.current())) return false
      const current = latest.current
      if (previewVersion !== undefined && current.base.version !== previewVersion) {
        setProblem('The trade changed. Review the refreshed assignment preview.')
        return false
      }
      const values = annotationInput(current.draft)
      if (!values.ok || current.invalid || current.conflict) return false
      const version = current.base.version
      try {
        const result = await save.mutateAsync({ version, input: { ...values.input, playbookChange: change } })
        applyAnnotation(result)
      } catch (error) {
        if (!unknownOutcome(error) && error instanceof GraphQLRequestError) {
          if (error.code !== 'CONFLICT') {
            setProblem(tradeErrorMessage(error, 'Could not apply this playbook.'))
            save.reset()
          }
          return false
        }
        // Resolve an interrupted response against the journal, never against the preview.
        const fresh = await reloadAnnotation()
        if ((fresh?.version ?? null) === version) {
          setProblem('The assignment was not saved. Try again.')
          save.reset()
          return false
        }
        const matches =
          change.action === 'CLEAR'
            ? !fresh?.playbook
            : fresh?.playbook?.id === change.id &&
              fresh.playbook.version === change.version &&
              selectionKey(selectedCards(fresh.playbook)) === selectionKey(change.selections) &&
              change.edgeIds.every((id) => fresh.edges.some((l) => l.id === id)) &&
              change.entryTacticIds.every((id) => fresh.entryTactics.some((l) => l.id === id))
        if (
          !fresh ||
          fresh.version !== (version ?? 0) + 1 ||
          !matches ||
          (current.base.id && current.base.id !== fresh.id)
        ) {
          setRemoteChanged(true)
          return false
        }
        applyAnnotation(fresh)
      }
      if (change.action === 'APPLY') {
        setSection('review')
        requestAnimationFrame(() => reviewTab.current?.focus())
      } else requestAnimationFrame(() => labelsTab.current?.focus())
      return true
    } catch {
      setProblem('Could not confirm the saved playbook. Load the latest version before editing.')
      setRemoteChanged(true)
      return false
    } finally {
      changing.current = false
      setAssigning(false)
    }
  }

  const draftLabels = (ids: string[]): LabelRef[] =>
    ids.flatMap((labelId) => {
      const label = catalog.data?.find((l) => l.id === labelId) ?? savedLabels.find((l) => l.id === labelId)
      return label
        ? [{ id: label.id, kind: label.kind, name: label.name, color: label.color, archived: label.archived }]
        : []
    })
  const chips = behaviorChips(draft.review ? { ...draft.behavior, ruleAdherence: null } : draft.behavior)
  const hasDetails =
    draft.review ||
    draft.edgeIds.length ||
    draft.entryTacticIds.length ||
    draft.tagIds.length ||
    draft.mistakeIds.length ||
    risk !== null ||
    chips.length

  const validationError = invalid === PENDING_IMAGE_MESSAGE ? null : invalid
  const saveFeedback = (
    <>
      {(validationError || problem || save.error || remoteChanged) && (
        <div role="alert" className="mb-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-destructive">
          <span>
            {validationError ??
              problem ??
              (saveConflict
                ? 'This note changed on another device, so your latest changes were not saved.'
                : remoteChanged
                  ? 'This note changed on another device. Your edits here are paused until you load it.'
                  : tradeErrorMessage(save.error, 'Could not save your changes.'))}
          </span>
          {!invalid && (!problem || conflict) && (
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="h-7 px-2.5 text-xs"
              disabled={save.isPending || reloading}
              onClick={() => {
                if (conflict) void reload()
                else void persist.current()
              }}
            >
              {conflict ? 'Load latest version' : 'Try again'}
            </Button>
          )}
        </div>
      )}
      <p role="status" className="flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground">
        {save.isPending || reloading ? (
          <>
            <LoaderCircle className="size-3.5 shrink-0 animate-spin" aria-hidden />
            {reloading ? 'Loading latest note…' : 'Saving…'}
          </>
        ) : dirty ? (
          <>
            <PencilLine className="size-3.5 shrink-0" aria-hidden />
            {invalid === PENDING_IMAGE_MESSAGE
              ? 'Waiting for image upload…'
              : invalid || save.error
                ? 'Not saved'
                : 'Editing…'}
          </>
        ) : base.savedAt ? (
          <>
            <Check className="size-3.5 shrink-0" aria-hidden />
            Saved {formatDateTime(base.savedAt)}
          </>
        ) : (
          'Changes save automatically'
        )}
      </p>
    </>
  )

  return (
    <Dialog
      open={detailsOpen}
      onOpenChange={(open) => {
        if (changing.current) return
        if (open) setSection('labels')
        setDetailsOpen(open)
      }}
    >
      <div className="@container/note-editor flex min-h-0 flex-1 flex-col">
        <ScrollArea className="min-h-0 flex-1 overflow-hidden [&>[data-slot=scroll-area-viewport]]:overscroll-contain">
          <fieldset
            disabled={reloading || assigning}
            className="mx-auto min-w-0 max-w-2xl px-6 py-7 @lg/note-editor:px-10 @lg/note-editor:py-9"
          >
            <div className="flex flex-wrap items-center gap-3">
              <div className="min-w-0 flex-1">{context}</div>
              <DialogTrigger render={<Button type="button" variant="outline" size="sm" className="ml-auto" />}>
                <SlidersHorizontal aria-hidden />
                Trade Detail
              </DialogTrigger>
            </div>
            {hasDetails ? (
              <ul aria-label="Trade Detail" className="mt-4 flex flex-wrap gap-1.5">
                {draft.review && (
                  <li className="rounded-md bg-muted px-2 py-1 text-xs">
                    {draft.review.snapshot.name} · {scoreLabel(draft.review.overall)}
                  </li>
                )}
                {draftLabels(draft.edgeIds).map((label) => (
                  <li key={label.id} className="contents">
                    <LabelChips labels={[label]} prefix="Edge" />
                  </li>
                ))}
                {draftLabels(draft.entryTacticIds).map((label) => (
                  <li key={label.id} className="contents">
                    <LabelChips labels={[label]} prefix="Entry" />
                  </li>
                ))}
                {draftLabels(draft.tagIds).map((label) => (
                  <li key={label.id} className="contents">
                    <LabelChips labels={[label]} />
                  </li>
                ))}
                {draftLabels(draft.mistakeIds).map((label) => (
                  <li key={label.id} className="contents">
                    <LabelChips labels={[label]} prefix="Mistake" />
                  </li>
                ))}
                {risk !== null && (
                  <li className="inline-flex h-6 items-center rounded-md bg-muted/70 px-2 text-xs tabular-nums dark:bg-white/8">
                    <span className="mr-1.5 text-muted-foreground">Risk</span>
                    {money(String(risk))}
                    {r !== null && <span className="ml-1.5 text-muted-foreground">· {rMultiple(String(r))}</span>}
                  </li>
                )}
                {chips.map((chip) => (
                  <li
                    key={chip}
                    className="inline-flex h-6 items-center rounded-md bg-muted/70 px-2 text-xs tabular-nums dark:bg-white/8"
                  >
                    {chip}
                  </li>
                ))}
              </ul>
            ) : (
              suggestedStop && (
                <p className="mt-4 text-xs text-muted-foreground">
                  Your {orderTypeLabel(suggestedStop.orderType)} order put the stop at {price(suggestedStop.price)}.{' '}
                  <button
                    type="button"
                    className="font-medium text-foreground underline underline-offset-4"
                    onClick={() => set({ initialStop: suggestedStop.price })}
                  >
                    Use it as the initial stop
                  </button>
                </p>
              )
            )}
            <PlanLink
              workspaceId={workspaceId}
              trade={trade}
              onLink={(plan) => set({ initialStop: plan.stop, plannedRisk: plan.risk })}
            />
            <div className="mt-6">
              <TradeNoteEditor
                key={editorRevision}
                workspaceId={workspaceId}
                imageFlushRef={imageFlushRef}
                tradeId={trade.id}
                fills={fills}
                initialValue={initialNotes}
                disabled={reloading || assigning}
                onChange={(notes) => set({ notes })}
                onError={setEditorProblem}
              />
            </div>
          </fieldset>
        </ScrollArea>
        <footer className="shrink-0 border-t border-border/60 px-6 py-3">{saveFeedback}</footer>
      </div>
      <DialogContent
        initialFocus={labelsTab}
        overlayClassName="bg-black/20 motion-reduce:animate-none"
        className="@container/note-editor top-(--detail-top) flex max-h-[calc(100dvh-var(--detail-top)-1rem)] w-[calc(100%-2rem)] translate-y-0 flex-col gap-0 overflow-hidden rounded-2xl p-0 font-sans shadow-xl [--detail-top:max(1rem,calc(50dvh-16rem))] sm:max-w-2xl motion-reduce:animate-none [&>[data-slot=dialog-close]]:top-4 [&>[data-slot=dialog-close]]:right-4"
      >
        <DialogHeader className="shrink-0 gap-1.5 pt-5 pr-14 pl-4 sm:pl-6">
          <DialogTitle className="font-[inherit] text-xl leading-7 font-semibold tracking-tight">
            Trade Detail
          </DialogTitle>
          <DialogDescription render={<div />} className="min-w-0">
            {context}
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex min-h-0 flex-col"
          onSubmit={(event) => {
            event.preventDefault()
            if (input.ok && !changing.current) {
              setDetailsOpen(false)
              void persist.current()
            }
          }}
        >
          <Tabs value={section} onValueChange={(value) => setSection(String(value))} className="min-h-0 gap-0">
            <div className="shrink-0 px-4 pt-5 sm:px-6">
              <TabsList aria-label="Trade detail sections" className="w-full group-data-horizontal/tabs:h-9">
                <TabsTrigger ref={labelsTab} value="labels">
                  <Tags className="max-[360px]:hidden" aria-hidden /> Labels
                </TabsTrigger>
                <TabsTrigger value="risk">
                  <Shield className="max-[360px]:hidden" aria-hidden /> Risk
                </TabsTrigger>
                <TabsTrigger ref={reviewTab} value="review">
                  <ListChecks className="max-[360px]:hidden" aria-hidden /> Review
                </TabsTrigger>
              </TabsList>
            </div>
            <DetailTab value="labels" disabled={reloading || assigning}>
              {trade.parentId ? (
                <Link
                  className="text-sm underline"
                  to="/w/$workspaceId/journal/$tradeId"
                  params={{ workspaceId, tradeId: trade.parentId }}
                >
                  Apply a playbook on the parent trade
                </Link>
              ) : (
                <TradePlaybook
                  tradeId={trade.id}
                  version={base.version}
                  workspaceId={workspaceId}
                  review={draft.review}
                  disabled={assigning || conflict || reloading}
                  onChange={assign}
                />
              )}
              <div className="grid gap-x-4 gap-y-4 sm:grid-cols-2">
                <FormField id={`${id}-tags`} label="Tags">
                  <LabelMultiSelect
                    id={`${id}-tags`}
                    kind="TAG"
                    value={draft.tagIds}
                    chosen={chosen(saved.tagIds)}
                    placeholder="Add a tag…"
                    onChange={(tagIds) => set({ tagIds })}
                    onError={setProblem}
                  />
                </FormField>
                <FormField id={`${id}-mistakes`} label="Mistakes">
                  <LabelMultiSelect
                    id={`${id}-mistakes`}
                    kind="MISTAKE"
                    value={draft.mistakeIds}
                    chosen={chosen(saved.mistakeIds)}
                    placeholder="Add a mistake…"
                    onChange={(mistakeIds) => set({ mistakeIds })}
                    onError={setProblem}
                  />
                </FormField>
              </div>
              <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 text-xs leading-5 text-muted-foreground">
                <span>Type to find or create a label.</span>
                <ManageLabelsDialog triggerStyle="link" />
              </div>
            </DetailTab>
            <DetailTab value="risk" disabled={reloading || assigning}>
              <div className="space-y-2">
                <div className="grid gap-3 min-[360px]:grid-cols-2 sm:gap-4">
                  <FormField id={`${id}-stop`} label="Initial stop">
                    <MoneyInput
                      id={`${id}-stop`}
                      value={draft.initialStop}
                      placeholder="0.00"
                      aria-describedby={`${id}-risk-hint`}
                      onChange={(event) => set({ initialStop: event.target.value })}
                    />
                  </FormField>
                  <FormField id={`${id}-risk`} label="Planned risk">
                    <MoneyInput
                      id={`${id}-risk`}
                      value={draft.plannedRisk}
                      placeholder="Optional"
                      aria-describedby={`${id}-risk-hint`}
                      onChange={(event) => set({ plannedRisk: event.target.value })}
                    />
                  </FormField>
                </div>
                <div id={`${id}-risk-hint`} className="space-y-1.5 text-xs leading-5 text-muted-foreground">
                  {suggestedStop && draft.initialStop.trim() === '' && (
                    <p>
                      Your {orderTypeLabel(suggestedStop.orderType)} order on {formatDate(suggestedStop.placedAt)} put
                      the stop at <span className="text-foreground tabular-nums">{price(suggestedStop.price)}</span>.{' '}
                      <button
                        type="button"
                        className="font-medium text-foreground underline underline-offset-4"
                        onClick={() => set({ initialStop: suggestedStop.price })}
                      >
                        Use it
                      </button>
                    </p>
                  )}
                  <p>Planned risk overrides the risk calculated from your stop.</p>
                </div>
              </div>
              <dl className="rounded-xl border border-border/70 tabular-nums">
                <div className="grid grid-cols-2 divide-x divide-border/70 py-4">
                  <div className="min-w-0 px-4">
                    <dt className="text-[13px] text-muted-foreground">Risk at entry</dt>
                    <dd className="mt-1 break-words text-xl font-semibold tracking-tight">
                      {money(risk?.toString() ?? null)}
                    </dd>
                  </div>
                  <div className="min-w-0 px-4">
                    <dt className="text-[13px] text-muted-foreground">R-multiple</dt>
                    <dd className="mt-1 break-words text-xl font-semibold tracking-tight">
                      {rMultiple(r?.toString() ?? null)}
                    </dd>
                  </div>
                </div>
                <div className="grid grid-cols-2 rounded-b-xl border-t border-border/70 bg-muted/35 py-3 text-xs">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1 px-4">
                    <dt className="text-muted-foreground">Avg. entry</dt>
                    <dd className="font-medium">{price(trade.avgEntry)}</dd>
                  </div>
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1 px-4">
                    <dt className="text-muted-foreground">Max size</dt>
                    <dd className="font-medium">{quantity(trade.maxQuantity)}</dd>
                  </div>
                </div>
              </dl>
            </DetailTab>
            <DetailTab value="review" disabled={reloading || assigning}>
              {draft.review && <Checklist review={draft.review} change={(review) => set({ review })} />}
              <MarketField
                value={draft.behavior.marketRegime}
                onChange={(marketRegime) => set({ behavior: { ...latest.current.draft.behavior, marketRegime } })}
              />
              {!draft.review && <p className="text-xs text-muted-foreground">Select the market again to clear it.</p>}
            </DetailTab>
          </Tabs>
          <DialogFooter className="m-0 shrink-0 flex-row items-center justify-between gap-3 bg-muted/20 px-4 py-3 sm:justify-between sm:px-6">
            <div className="min-w-0">{saveFeedback}</div>
            <Button type="submit" disabled={assigning} className="h-9 shrink-0 px-6">
              Done
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
