import { Tabs } from '@base-ui/react/tabs'
import { BehaviorTab } from '@/components/analytics/behavior-tab'
import { EdgesTab } from '@/components/analytics/edges-tab'
import { OverviewTab } from '@/components/analytics/overview-tab'
import { RiskTab } from '@/components/analytics/risk-tab'
import { DashboardCardSkeleton } from '@/components/home/dashboard-card'
import { Card } from '@/components/ui/card'
import { tabClass, tabListClass } from '@/components/ui/tab-styles'
import { TooltipProvider } from '@/components/ui/tooltip'
import type { useTradeStats } from '@/lib/client/analytics/stats'
import { type PeriodRange, marketDate } from '@/lib/client/home/home-model'
import { tradeErrorMessage } from '@/lib/client/trades/trades-model'

const TABS = [
  { value: 'overview', label: 'Overview' },
  { value: 'risk', label: 'Risk & R' },
  { value: 'edges', label: 'Edges' },
  { value: 'behavior', label: 'Behavior' },
] as const

export type AnalyticsTab = (typeof TABS)[number]['value']

export default function JournalAnalytics({
  workspaceId,
  tab,
  onTabChange,
  stats,
  range,
  now,
}: {
  workspaceId: string
  tab: AnalyticsTab
  onTabChange: (tab: AnalyticsTab) => void
  stats: ReturnType<typeof useTradeStats>
  range: PeriodRange
  now: Date
}) {
  const dates = range.from ? { closedFrom: marketDate(new Date(range.from)), closedTo: marketDate(now) } : null
  const data = stats.data

  return (
    <TooltipProvider delay={150}>
      <div className="@container/main">
        <Tabs.Root value={tab} onValueChange={onTabChange}>
          <Tabs.List aria-label="Analytics views" className={tabListClass}>
            {TABS.map((option) => (
              <Tabs.Tab key={option.value} value={option.value} className={tabClass}>
                {option.label}
              </Tabs.Tab>
            ))}
          </Tabs.List>

          <div className={`pt-4 transition-opacity duration-200 ${stats.isPlaceholderData ? 'opacity-60' : ''}`}>
            {stats.isError ? (
              <p role="alert" className="rounded-xl border border-border/70 bg-card p-5 text-sm text-destructive">
                {tradeErrorMessage(stats.error, 'Could not load your analytics.')}
              </p>
            ) : stats.isPending || !data ? (
              <div className="flex flex-col gap-4">
                <DashboardCardSkeleton height="h-40" />
                <DashboardCardSkeleton height="h-64" />
              </div>
            ) : data.trades === 0 ? (
              <Card className="items-center gap-2 px-6 py-12 text-center shadow-none">
                <h2 className="font-medium">No trades closed in the {range.phrase}</h2>
                <p className="max-w-sm text-sm leading-6 text-muted-foreground">
                  Pick a longer period above, or close some trades to see your analytics.
                </p>
              </Card>
            ) : (
              <>
                <Tabs.Panel value="overview" className="outline-none">
                  <OverviewTab stats={data} phrase={range.phrase} />
                </Tabs.Panel>
                <Tabs.Panel value="risk" className="outline-none">
                  <RiskTab stats={data} phrase={range.phrase} />
                </Tabs.Panel>
                <Tabs.Panel value="edges" className="outline-none">
                  <EdgesTab stats={data} phrase={range.phrase} workspaceId={workspaceId} dates={dates} />
                </Tabs.Panel>
                <Tabs.Panel value="behavior" className="outline-none">
                  <BehaviorTab stats={data} phrase={range.phrase} workspaceId={workspaceId} dates={dates} />
                </Tabs.Panel>
              </>
            )}
          </div>
        </Tabs.Root>
      </div>
    </TooltipProvider>
  )
}
