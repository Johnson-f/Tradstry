import { Link } from '@tanstack/react-router'
import { BookOpen, ChevronDown } from 'lucide-react'
import { useId, useState } from 'react'
import { Toggles } from '@/components/trades/behavior-fields'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  type Assignment,
  type Review,
  type RuleState,
  type Rule,
  type Score,
  scoreLabel,
  usePlaybook,
  usePlaybooks,
  useAssignmentPreview,
} from '@/lib/client/trades/playbooks'
import { Guidance } from './playbook-editor'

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
  const [variationId, setVariationId] = useState('')
  const [remove, setRemove] = useState(false)
  const current = review?.snapshot
  const definition = usePlaybook(id)
  const book = definition.data
  const active = book?.variations?.filter((v) => !v.archived) ?? []
  const selected = active.find((v) => v.id === variationId) ?? (active.length === 1 ? active[0] : undefined)
  const available = !!book && !book.archived && (!book.variations?.length || !!selected)
  const change: Assignment | null =
    remove && current
      ? { action: 'CLEAR', id: current.id }
      : available
        ? {
            action: 'APPLY',
            id: book.id,
            version: book.version,
            variationId: selected?.id,
            edgeIds: (selected ?? book).edges.filter((l) => !l.archived).map((l) => l.id),
            entryTacticIds: (selected ?? book).entryTactics.filter((l) => !l.archived).map((l) => l.id),
          }
        : null
  const preview = useAssignmentPreview(workspaceId, tradeId, version, open ? change : null)
  const result = preview.data
  const options = catalog.data?.filter((b) => !b.archived && b.name.toLowerCase().includes(search.trim().toLowerCase()))
  function close() {
    setOpen(false)
    setId('')
    setVariationId('')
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
          {current.variation && ' · ' + current.variation.name}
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
              setVariationId(current?.variation?.id ?? '')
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
                      setVariationId('')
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
                    onChange={(e) => setSearch(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') e.preventDefault()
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
                            setVariationId('')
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
              {!!book?.variations?.length && (
                <fieldset className="space-y-2">
                  <legend className="mb-2 font-medium">Choose a variation</legend>
                  {active.map((v) => (
                    <label
                      key={v.id}
                      className={`flex cursor-pointer items-start gap-3 rounded-lg border p-3 ${selected?.id === v.id ? 'border-foreground/40 bg-muted/40' : ''}`}
                    >
                      <input
                        type="radio"
                        name={tradeId + '-variation'}
                        value={v.id}
                        checked={selected?.id === v.id}
                        disabled={disabled}
                        onChange={() => setVariationId(v.id)}
                        className="mt-1"
                      />
                      <span className="min-w-0">
                        <span className="block break-words font-medium">{v.name}</span>
                        <span className="block break-words text-xs text-muted-foreground">
                          {[...v.edges, ...v.entryTactics]
                            .filter((l) => !l.archived)
                            .map((l) => l.name)
                            .join(' · ') || 'No labels'}
                        </span>
                      </span>
                    </label>
                  ))}
                  {!active.length && <p role="alert">Restore or add a variation in the playbook before applying it.</p>}
                </fieldset>
              )}
            </>
          )}
          {change && preview.isPending && <p role="status">Preparing the review…</p>}
          {preview.isError && (
            <div role="alert" className="space-y-2">
              <p>Could not prepare this assignment. Your trade has not changed.</p>
              <Button
                type="button"
                variant="outline"
                onClick={() => {
                  void definition.refetch()
                  void preview.refetch()
                }}
              >
                Refresh preview
              </Button>
            </div>
          )}
          {result && !preview.isError && (
            <div className="space-y-3">
              {result.snapshot && (
                <div className="space-y-3">
                  {(['entryRules', 'exitRules'] as const).map(
                    (section) =>
                      result.snapshot![section].length > 0 && (
                        <section key={section}>
                          <h4 className="font-medium">{section === 'entryRules' ? 'Entry rules' : 'Exit rules'}</h4>
                          <ol className="list-decimal space-y-1 pl-5">
                            {result.snapshot![section].map((rule) => (
                              <li key={rule.id} className="break-words">
                                {rule.text}
                                {result.snapshot?.variation && (
                                  <span className="ml-2 text-xs text-muted-foreground">
                                    {(section === 'entryRules'
                                      ? result.snapshot.sharedEntryRuleIds
                                      : result.snapshot.sharedExitRuleIds
                                    )?.includes(rule.id)
                                      ? 'Shared'
                                      : result.snapshot.variation.name}
                                  </span>
                                )}
                              </li>
                            ))}
                          </ol>
                        </section>
                      ),
                  )}
                  <Guidance book={result.snapshot} collapsible />
                </div>
              )}
              {result.addedLabels.length > 0 && <p>Adding {result.addedLabels.map((l) => l.name).join(', ')}.</p>}
              {result.removedLabels.length > 0 && (
                <p>
                  Removing labels added by the previous assignment —{' '}
                  {result.removedLabels.map((l) => l.name).join(', ')}.
                </p>
              )}
              {result.retainedLegacyLabels.length > 0 && (
                <p className="text-muted-foreground">
                  Keeping earlier labels because their original source is unknown —{' '}
                  {result.retainedLegacyLabels.map((l) => l.name).join(', ')}.
                </p>
              )}
              {current && !result.unchanged && (
                <p role="alert">
                  This replaces the old checklist and clears {result.answersToClear} recorded answers, including shared
                  answers. Notes, risk and independently recorded labels stay.
                </p>
              )}
            </div>
          )}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="outline" disabled={disabled} onClick={close}>
              Cancel
            </Button>
            {change && (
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

export function Checklist({ review, change }: { review: Review; change: (value: Review) => void }) {
  const { snapshot, answers } = review
  const prefix = useId()
  function choose(ruleId: string, state: RuleState | null) {
    const next = answers.filter((a) => a.ruleId !== ruleId)
    if (state) next.push({ ruleId, state })
    function score(rules: Rule[]): Score {
      const states = rules.map((rule) => next.find((a) => a.ruleId === rule.id)?.state)
      return {
        followed: states.filter((s) => s === 'FOLLOWED').length,
        broken: states.filter((s) => s === 'BROKEN').length,
        notApplicable: states.filter((s) => s === 'NOT_APPLICABLE').length,
        pending: states.filter((s) => !s).length,
      }
    }
    change({
      ...review,
      answers: next,
      entry: score(snapshot.entryRules),
      exit: score(snapshot.exitRules),
      overall: score([...snapshot.entryRules, ...snapshot.exitRules]),
    })
  }
  return (
    <section className="space-y-4 border-b pb-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex min-w-0 items-center gap-2 font-semibold [overflow-wrap:anywhere]">
          <BookOpen className="size-4 shrink-0 text-muted-foreground" aria-hidden />
          {snapshot.name}
          {snapshot.variation && ' · ' + snapshot.variation.name}
        </h3>
        <span className="rounded-md bg-muted px-2 py-1 text-xs font-medium tabular-nums" aria-live="polite">
          Overall · {scoreLabel(review.overall)}
        </span>
      </div>
      <Guidance book={snapshot} collapsible />
      {(['entry', 'exit'] as const)
        .filter((key) => snapshot[`${key}Rules`].length > 0)
        .map((key) => (
          <section key={key}>
            <div className="flex justify-between text-sm font-medium">
              <h4>{key === 'entry' ? 'Entry rules' : 'Exit rules'}</h4>
              <span className="text-muted-foreground tabular-nums">{scoreLabel(review[key])}</span>
            </div>
            {snapshot[`${key}Rules`].map((rule, index) => (
              <div key={rule.id}>
                {snapshot.variation &&
                  (index === 0 ||
                    (key === 'entry' ? snapshot.sharedEntryRuleIds : snapshot.sharedExitRuleIds)?.includes(rule.id) !==
                      (key === 'entry' ? snapshot.sharedEntryRuleIds : snapshot.sharedExitRuleIds)?.includes(
                        snapshot[`${key}Rules`][index - 1].id,
                      )) && (
                    <h5 className="mt-3 text-xs font-medium text-muted-foreground">
                      {(key === 'entry' ? snapshot.sharedEntryRuleIds : snapshot.sharedExitRuleIds)?.includes(rule.id)
                        ? 'Shared rules'
                        : snapshot.variation.name}
                    </h5>
                  )}

                <div
                  key={rule.id}
                  className="flex flex-wrap items-center justify-between gap-2 border-b border-border/60 py-3 last:border-0 last:pb-0"
                >
                  <span id={prefix + rule.id} className="min-w-0 flex-[1_1_14rem] break-words text-sm">
                    {rule.text}
                  </span>
                  <Toggles
                    labelledBy={prefix + rule.id}
                    options={choices}
                    value={answers.find((a) => a.ruleId === rule.id)?.state ?? null}
                    onChange={(state) => choose(rule.id, state)}
                  />
                </div>
              </div>
            ))}
          </section>
        ))}
      <p className="text-xs text-muted-foreground">Select again to clear. “Not applicable” skips the rule.</p>
    </section>
  )
}
