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
} from '@/lib/client/trades/playbooks'
import { Guidance } from './playbook-editor'

export function TradePlaybook({
  workspaceId,
  review,
  onChange,
  disabled,
}: {
  workspaceId: string
  review?: Review | null
  onChange: (change: Assignment) => Promise<boolean>
  disabled: boolean
}) {
  const catalog = usePlaybooks()
  const [open, setOpen] = useState(false)
  const [search, setSearch] = useState('')
  const [id, setId] = useState('')
  const [remove, setRemove] = useState(false)
  const preview = usePlaybook(id)
  const current = review?.snapshot
  const latest = catalog.data?.find((b) => b.id === current?.id)
  const options = catalog.data?.filter(
    (b) => !b.archived && b.id !== current?.id && b.name.toLowerCase().includes(search.trim().toLowerCase()),
  )
  const book = preview.data
  const defaults = book ? [...book.edges, ...book.entryTactics] : []
  function close() {
    setOpen(false)
    setSearch('')
    setId('')
    setRemove(false)
  }
  async function confirm() {
    if (remove && current) {
      if (await onChange({ action: 'CLEAR', id: current.id })) close()
    } else if (book && !book.archived) {
      const ok = await onChange({
        action: 'APPLY',
        id: book.id,
        version: book.version,
        edgeIds: book.edges.filter((l) => !l.archived).map((l) => l.id),
        entryTacticIds: book.entryTactics.filter((l) => !l.archived).map((l) => l.id),
      })
      if (ok) close()
      else void preview.refetch()
    }
  }
  return (
    <section className="space-y-3 rounded-xl border border-border/70 bg-muted/25 p-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex items-center gap-2 text-sm font-medium">
          <BookOpen className="size-4" aria-hidden />
          Playbook
        </h3>
        {latest ? (
          <Link
            className="text-xs text-muted-foreground underline-offset-4 hover:underline"
            to="/w/$workspaceId/playbooks/$playbookId"
            params={{ workspaceId, playbookId: latest.id }}
          >
            {latest.name === current?.name ? 'View playbook' : 'View ' + latest.name}
          </Link>
        ) : (
          <Link
            className="text-xs text-muted-foreground hover:underline"
            to="/w/$workspaceId/playbooks"
            params={{ workspaceId }}
          >
            {catalog.data?.some((b) => !b.archived) ? 'View library' : 'Create playbook'}
          </Link>
        )}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {current && (
          <span className="mr-auto min-w-0 break-words text-sm font-medium">
            {current.name}
            {latest?.archived
              ? ' · Archived'
              : latest && latest.version !== current.version
                ? ' · Earlier version'
                : ''}
          </span>
        )}
        {!open && (
          <>
            <Button type="button" variant="outline" disabled={disabled} onClick={() => setOpen(true)}>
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
          </>
        )}
      </div>
      {open && (
        <div className="space-y-3 rounded-xl border p-3 text-sm">
          {!id && !remove && (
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
                      key={option.id}
                      type="button"
                      className="block w-full rounded-md px-2 py-2 text-left hover:bg-muted focus-visible:bg-muted"
                      onClick={() => setId(option.id)}
                    >
                      {option.name}
                    </button>
                  ))}
                  {catalog.isPending ? 'Loading…' : !options?.length ? 'No other matching playbooks.' : null}
                </div>
              )}
            </>
          )}
          {id &&
            (preview.isError || book?.archived ? (
              <p role="alert">This playbook is unavailable. Choose another.</p>
            ) : !book ? (
              <p role="status">Loading…</p>
            ) : (
              <>
                <p className="font-semibold">{book.name}</p>
                <p>
                  {book.entryRules.length} entry rules · {book.exitRules.length} exit rules
                </p>
                {defaults.length > 0 && (
                  <p className="break-words">
                    Labels to add —{' '}
                    {defaults
                      .filter((l) => !l.archived)
                      .map((l) => l.name)
                      .join(', ') || 'None'}
                  </p>
                )}
                {defaults.some((l) => l.archived) && (
                  <p>
                    Archived labels will be skipped —{' '}
                    {defaults
                      .filter((l) => l.archived)
                      .map((l) => l.name)
                      .join(', ')}
                  </p>
                )}
              </>
            ))}
          {current && (remove || book) && (
            <p role="alert">
              This removes the old checklist and answers from this trade and takes it out of {current.name} results.
              Your trade labels and notes stay.
            </p>
          )}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="outline" disabled={disabled} onClick={close}>
              Cancel
            </Button>
            {(remove || (book && !book.archived && !preview.isError)) && (
              <Button type="button" disabled={disabled || preview.isFetching} onClick={() => void confirm()}>
                {remove ? 'Remove playbook' : current ? 'Replace playbook' : 'Apply playbook'}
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
            {snapshot[`${key}Rules`].map((rule) => (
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
            ))}
          </section>
        ))}
      <p className="text-xs text-muted-foreground">Select again to clear. “Not applicable” skips the rule.</p>
    </section>
  )
}
