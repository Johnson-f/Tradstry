import { Link } from '@tanstack/react-router'
import { ArrowUpRight, ChevronDown, History, Link2, RotateCcw, SkipForward, Trash2 } from 'lucide-react'
import { useId, useMemo, useState } from 'react'
import { CardsSkeleton } from '@/components/plans/calculator-skeletons'
import { ChoiceToggle } from '@/components/plans/calculator-bits'
import { DirectionBadge, Pnl } from '@/components/trades/trade-bits'
import { Button, buttonVariants } from '@/components/ui/button'
import { ScrollArea } from '@/components/ui/scroll-area'
import { formatSize, type TradePlan, unitLabel } from '@/lib/client/plans/plan-model'
import { useDeletePlan, useSkipPlan } from '@/lib/client/plans/plans'
import { useTrade } from '@/lib/client/trades/trades'
import { STATUS_LABEL, instrumentLabel, money, price, quantity, tradeErrorMessage } from '@/lib/client/trades/trades-model'
import { formatDate } from '@/lib/format'

type Filter = 'ALL' | 'LINKED' | 'SKIPPED'

function LinkedTradeResult({ workspaceId, tradeId }: { workspaceId: string; tradeId: string }) {
  const detail = useTrade(workspaceId, tradeId)
  if (detail.isPending)
    return (
      <p role="status" className="text-sm text-muted-foreground">
        Loading trade result…
      </p>
    )
  const trade = detail.data?.trade
  if (!trade) {
    return detail.isError ? (
      <div role="alert" className="text-sm">
        Couldn’t load the linked trade.{' '}
        <button type="button" className="underline underline-offset-4" onClick={() => void detail.refetch()}>
          Retry
        </button>
      </div>
    ) : (
      <p className="text-sm text-muted-foreground">The linked trade is unavailable.</p>
    )
  }
  const open = trade.status === 'open'
  const peakUnit = trade.kind === 'single' && (trade.assetClass === 'stock' || trade.assetClass === 'option')
    ? unitLabel(trade.assetClass === 'stock' ? 'STOCK' : 'OPTION', Number(trade.maxQuantity))
    : null
  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <h5 className="font-medium">{instrumentLabel(trade)}</h5>
        <span className="text-xs text-muted-foreground">{STATUS_LABEL[trade.status]}</span>
      </div>
      <dl className="mt-3 grid gap-2 text-xs [&>div]:flex [&>div]:justify-between [&>div]:gap-2 [&_dt]:text-muted-foreground [&_dd]:font-medium [&_dd]:tabular-nums">
        <div>
          <dt>Average entry</dt>
          <dd>{price(trade.avgEntry)}</dd>
        </div>
        <div>
          <dt>Peak size</dt>
          <dd>{quantity(trade.maxQuantity)}{peakUnit && ` ${peakUnit}`}</dd>
        </div>
        <div className="border-t pt-2">
          <dt>{open ? 'Unrealised P&L' : 'Net P&L'}</dt>
          <dd>
            <Pnl value={open ? trade.unrealized : trade.net} />
          </dd>
        </div>
      </dl>
    </>
  )
}

function SkippedPlanActions({
  workspaceId,
  plan,
  onChange,
}: {
  workspaceId: string
  plan: TradePlan
  onChange: (message: string) => void
}) {
  const reopen = useSkipPlan(workspaceId)
  const remove = useDeletePlan(workspaceId)
  const busy = reopen.isPending || remove.isPending
  const error = reopen.error ?? remove.error
  async function reportChange(request: Promise<unknown>, message: string) {
    try {
      await request
      onChange(message)
    } catch {
      // The mutation's error stays visible on this record.
    }
  }
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={busy}
          onClick={() =>
            void reportChange(reopen.mutateAsync({ id: plan.id, skipped: false }), `${plan.symbol} reopened.`)
          }
        >
          <RotateCcw aria-hidden /> Reopen plan
        </Button>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="text-muted-foreground hover:text-destructive"
          disabled={busy}
          onClick={() =>
            void reportChange(remove.mutateAsync(plan.id), `${plan.symbol} plan deleted.`)
          }
        >
          <Trash2 aria-hidden /> Delete plan
        </Button>
      </div>
      {error && (
        <p role="alert" className="text-xs text-destructive">
          {tradeErrorMessage(error, 'Could not change the plan. Try again.')}
        </p>
      )}
    </>
  )
}

function HistoryRecord({
  workspaceId,
  plan,
  expanded,
  onToggle,
  onOpenTrade,
  onChange,
}: {
  workspaceId: string
  plan: TradePlan
  expanded: boolean
  onToggle: () => void
  onOpenTrade: () => void
  onChange: (message: string) => void
}) {
  const id = useId()
  const linked = plan.status === 'LINKED'
  const StatusIcon = linked ? Link2 : SkipForward
  return (
    <li className="min-w-0 bg-background">
      <button
        type="button"
        aria-expanded={expanded}
        aria-controls={id}
        onClick={onToggle}
        className="flex w-full items-center justify-between gap-3 px-3 py-3 text-left hover:bg-muted/40 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring sm:px-4"
      >
        <span className="grid min-w-0 gap-1">
          <span className="flex flex-wrap items-center gap-2">
            <span className="text-base font-semibold tracking-tight wrap-anywhere">{plan.symbol}</span>
            <DirectionBadge direction={plan.direction === 'LONG' ? 'long' : 'short'} />
          </span>
          <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
            <StatusIcon className="size-3.5" aria-hidden /> {linked ? 'Linked' : 'Skipped'}
            <span aria-hidden>·</span> {plan.assetClass === 'OPTION' ? 'Option' : 'Stock'}
          </span>
        </span>
        <span className="flex shrink-0 items-center gap-2 sm:gap-4">
          <span className="grid gap-1 text-right tabular-nums">
            <span className="text-sm font-medium">{formatSize(Number(plan.quantity), plan.assetClass)}</span>
            <span className="text-xs text-muted-foreground">
              {money(plan.actualRisk ?? plan.risk)} {plan.actualRisk === null ? 'risk budget' : 'risk at stop'}
            </span>
          </span>
          <ChevronDown
            className={`size-4 text-muted-foreground ${expanded ? 'rotate-180' : ''}`}
            aria-hidden
          />
        </span>
      </button>
      <div id={id} hidden={!expanded}>
        {expanded && (
          <div className="grid gap-4 border-t bg-muted/20 p-3 sm:p-4">
            <div className={linked ? 'grid items-start gap-4 sm:grid-cols-2' : ''}>
              <section aria-label="Planned trade">
                <h4 className="mb-3 text-sm font-semibold">Planned trade</h4>
                <dl className="grid grid-cols-2 gap-x-3 gap-y-3 text-xs [&_dt]:text-muted-foreground [&_dd]:mt-1 [&_dd]:text-sm [&_dd]:font-medium [&_dd]:tabular-nums">
                  <div>
                    <dt>{plan.tranches.length > 1 ? 'Average entry' : 'Entry price'}</dt>
                    <dd>{price(plan.entry)}</dd>
                  </div>
                  <div>
                    <dt>Stop loss</dt>
                    <dd>{price(plan.stop)}</dd>
                  </div>
                  <div>
                    <dt>Position value</dt>
                    <dd>{money(plan.cost)}</dd>
                  </div>
                  <div>
                    <dt>Risk budget</dt>
                    <dd>{money(plan.risk)}</dd>
                  </div>
                  {plan.target !== null && (
                    <div>
                      <dt>Profit target</dt>
                      <dd>{price(plan.target)}</dd>
                    </div>
                  )}
                </dl>
              </section>
              {linked && (
                <section aria-label="Linked trade" className="min-w-0 rounded-lg border bg-background p-3">
                  <h4 className="mb-2 text-xs text-muted-foreground">Linked trade</h4>
                  {plan.tradeId ? (
                    <LinkedTradeResult workspaceId={workspaceId} tradeId={plan.tradeId} />
                  ) : (
                    <p className="text-sm">Trade unavailable.</p>
                  )}
                </section>
              )}
            </div>
            {plan.tranches.length > 1 && (
              <section aria-label="Planned entries" className="border-t pt-3">
                <h4 className="mb-2 text-sm font-medium">Planned entries</h4>
                <ol className="divide-y">
                  {plan.tranches.map((entry, index) => (
                    <li
                      key={index}
                      className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 py-2 text-xs tabular-nums"
                    >
                      <span>
                        {formatSize(Number(entry.quantity), plan.assetClass)} at {price(entry.entry)}
                      </span>
                      <span className="text-muted-foreground">
                        {Number(entry.percent)}% of budget · {money(entry.risk)} at stop
                      </span>
                    </li>
                  ))}
                </ol>
              </section>
            )}
            {plan.note && (
              <div className="border-t pt-3">
                <h4 className="text-xs text-muted-foreground">Trade note</h4>
                <p className="mt-1 whitespace-pre-wrap text-sm wrap-anywhere">{plan.note}</p>
              </div>
            )}
            <p className="text-xs text-muted-foreground">
              Created {formatDate(plan.createdAt)}
              {plan.roundUp && ' · Sizes rounded up'}
            </p>
            {linked ? (
              plan.tradeId && (
                <Link
                  to="/w/$workspaceId/journal/$tradeId"
                  params={{ workspaceId, tradeId: plan.tradeId }}
                  onClick={onOpenTrade}
                  className={buttonVariants({ size: 'sm', variant: 'outline', className: 'justify-self-start' })}
                >
                  Open trade <ArrowUpRight aria-hidden />
                </Link>
              )
            ) : (
              <SkippedPlanActions workspaceId={workspaceId} plan={plan} onChange={onChange} />
            )}
          </div>
        )}
      </div>
    </li>
  )
}

export function HistoryTab({
  workspaceId,
  plans,
  loading,
  failed,
  onRetry,
  onOpenTrade,
  onPlans,
  onCalculator,
}: {
  workspaceId: string
  plans: TradePlan[] | undefined
  loading: boolean
  failed: boolean
  onRetry: () => void
  onOpenTrade: () => void
  onPlans: () => void
  onCalculator: () => void
}) {
  const [filter, setFilter] = useState<Filter>('ALL')
  const [expanded, setExpanded] = useState<string | null>(null)
  const [feedback, setFeedback] = useState('')
  const history = useMemo(
    () =>
      (plans ?? [])
        .filter((plan) => plan.status !== 'OPEN')
        .sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt)),
    [plans],
  )
  const groups = useMemo(() => {
    const byDate = new Map<string, TradePlan[]>()
    for (const plan of history) {
      if (filter !== 'ALL' && plan.status !== filter) continue
      const date = formatDate(plan.updatedAt)
      const list = byDate.get(date)
      if (list) list.push(plan)
      else byDate.set(date, [plan])
    }
    return [...byDate]
  }, [history, filter])
  const linked = history.filter((plan) => plan.status === 'LINKED').length
  const openCount = (plans?.length ?? 0) - history.length
  return (
    <>
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b py-3">
        <h3 className="font-semibold">Plan history</h3>
        {history.length > 0 && (
          <ChoiceToggle
            label="Filter plan history"
            value={filter}
            options={[
              { value: 'ALL', label: `All (${history.length})` },
              { value: 'LINKED', label: `Linked (${linked})` },
              { value: 'SKIPPED', label: `Skipped (${history.length - linked})` },
            ]}
            onChange={(value) => {
              setFilter(value)
              setExpanded(null)
              setFeedback('')
            }}
          />
        )}
      </div>
      <ScrollArea className="-mr-4 grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)] [&>[data-slot=scroll-area-viewport]]:h-auto">
        <div className="grid content-start gap-5 pt-4 pr-5 pb-3 pl-1">
          {loading ? (
            <CardsSkeleton label="Loading your plan history" />
          ) : failed && !plans ? (
            <div role="alert" className="space-y-3 rounded-xl border p-5">
              <p className="text-sm">Couldn’t load your plan history.</p>
              <Button size="sm" variant="outline" onClick={onRetry}>
                Try again
              </Button>
            </div>
          ) : history.length === 0 ? (
            <section className="overflow-hidden rounded-xl border">
              <div className="grid justify-items-start gap-2 p-5 sm:p-6">
                <History className="mb-1 size-5 text-muted-foreground" aria-hidden />
                <h4 className="font-semibold">No plan history yet</h4>
                <p className="text-sm text-muted-foreground">
                  Plans appear here when you link them to a journal trade or mark them as skipped.
                </p>
              </div>
              <div className="flex flex-wrap items-center justify-between gap-2 border-t bg-muted/30 px-5 py-3">
                {openCount > 0 && (
                  <span className="text-sm">
                    {openCount} open {openCount === 1 ? 'plan' : 'plans'}
                  </span>
                )}
                <Button variant="outline" size="sm" onClick={openCount ? onPlans : onCalculator}>
                  {openCount ? 'Go to Plans' : 'Size a position'}
                </Button>
              </div>
            </section>
          ) : groups.length === 0 ? (
            <div className="space-y-2 py-4">
              <p className="text-sm text-muted-foreground">
                No {filter === 'LINKED' ? 'linked' : 'skipped'} plans.
              </p>
              <Button size="sm" variant="outline" onClick={() => setFilter('ALL')}>
                Show all plans
              </Button>
            </div>
          ) : (
            groups.map(([date, records]) => (
              <section key={date} aria-label={`Updated ${date}`}>
                <h4 className="mb-2 text-xs font-medium text-muted-foreground">Updated {date}</h4>
                <ul className="divide-y overflow-hidden rounded-xl border">
                  {records.map((plan) => (
                    <HistoryRecord
                      key={plan.id}
                      workspaceId={workspaceId}
                      plan={plan}
                      expanded={expanded === plan.id}
                      onToggle={() => setExpanded(expanded === plan.id ? null : plan.id)}
                      onOpenTrade={onOpenTrade}
                      onChange={setFeedback}
                    />
                  ))}
                </ul>
              </section>
            ))
          )}
          <p role="status" className="text-xs text-muted-foreground empty:hidden">
            {feedback}
          </p>
        </div>
      </ScrollArea>
    </>
  )
}
