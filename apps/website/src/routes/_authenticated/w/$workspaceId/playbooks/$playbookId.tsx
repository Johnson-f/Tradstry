import { createFileRoute, Link } from '@tanstack/react-router'
import {
  Archive,
  ArchiveRestore,
  ChartNoAxesColumn,
  ChevronLeft,
  ListChecks,
  Link2,
  LogIn,
  LogOut,
  MousePointer2,
  Pencil,
  Table2,
  Target,
} from 'lucide-react'
import { useState } from 'react'
import { Guidance, PlaybookEditor } from '@/components/playbooks/playbook-editor'
import { Pnl } from '@/components/trades/trade-bits'
import { TradesTable } from '@/components/trades/trades-table'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { usePlaybook, usePlaybookStats, useWritePlaybook, type Playbook } from '@/lib/client/trades/playbooks'
import { useTrades } from '@/lib/client/trades/trades'
import { tradeErrorMessage } from '@/lib/client/trades/trades-model'

export const Route = createFileRoute('/_authenticated/w/$workspaceId/playbooks/$playbookId')({
  component: Detail,
})

function Detail() {
  const { workspaceId, playbookId } = Route.useParams()
  const query = usePlaybook(playbookId)
  const book = query.data
  if (!book)
    return query.isError ? (
      <div role="alert">
        Could not load this playbook.{' '}
        <Button variant="outline" onClick={() => void query.refetch()}>
          Retry
        </Button>
      </div>
    ) : (
      <p role="status">Loading playbook…</p>
    )
  return (
    <div className="mx-auto w-full max-w-6xl space-y-5 pb-10 font-sans sm:px-3">
      <Link
        to="/w/$workspaceId/playbooks"
        params={{ workspaceId }}
        className="inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
      >
        <ChevronLeft className="size-4" />
        Playbooks
      </Link>
      {query.isError && (
        <div role="alert">
          Showing an older version.{' '}
          <Button variant="outline" onClick={() => void query.refetch()}>
            Refresh
          </Button>
        </div>
      )}
      <Book key={book.id} book={book} workspaceId={workspaceId} />
    </div>
  )
}

function Book({ book, workspaceId }: { book: Playbook; workspaceId: string }) {
  const [editing, setEditing] = useState(false)
  const write = useWritePlaybook()
  const close = () => setEditing(false)
  return (
    <>
      <header className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="min-w-0 text-2xl font-semibold tracking-tight [overflow-wrap:anywhere] sm:text-[28px]">
          {book.name}
          {book.archived && (
            <Badge variant="secondary" className="ml-3 align-middle">
              Archived
            </Badge>
          )}
        </h1>
        <div className="flex gap-2">
          <Button
            disabled={write.isPending}
            variant="outline"
            onClick={() => write.mutate({ book, archive: !book.archived })}
          >
            {book.archived ? <ArchiveRestore /> : <Archive />}
            {book.archived ? 'Restore' : 'Archive'}
          </Button>
          <Button disabled={write.isPending} onClick={() => setEditing(true)}>
            <Pencil />
            Edit playbook
          </Button>
        </div>
      </header>
      {write.error && (
        <p role="alert" className="text-destructive">
          {tradeErrorMessage(write.error, 'Could not confirm this change. Refresh and try again.')}
        </p>
      )}
      <Tabs defaultValue="overview" className="min-w-0 gap-6">
        <TabsList aria-label="Playbook sections" className="w-full group-data-horizontal/tabs:h-9 sm:w-fit">
          <TabsTrigger value="overview" className="max-sm:text-[13px] sm:px-3">
            <ChartNoAxesColumn className="hidden sm:block" aria-hidden />
            Overview
          </TabsTrigger>
          <TabsTrigger value="trades" className="max-sm:text-[13px] sm:px-3">
            <Table2 className="hidden sm:block" aria-hidden />
            Trades
          </TabsTrigger>
          <TabsTrigger value="rules" className="max-sm:text-[13px] sm:px-3">
            <ListChecks className="hidden sm:block" aria-hidden />
            Rules &amp; Notes
          </TabsTrigger>
        </TabsList>
        <TabsContent value="overview">
          <Overview workspaceId={workspaceId} id={book.id} />
        </TabsContent>
        <TabsContent value="trades">
          <LinkedTrades workspaceId={workspaceId} id={book.id} />
        </TabsContent>
        <TabsContent value="rules" className="min-w-0">
          <RulesAndNotes book={book} />
        </TabsContent>
      </Tabs>
      {editing && <PlaybookEditor current={book} onClose={close} onSaved={close} />}
    </>
  )
}

function RulesAndNotes({ book }: { book: Playbook }) {
  type Rules = Pick<Playbook, 'entryRules' | 'exitRules'>
  const playbookSource = { name: `Playbook: ${book.name}`, rules: book }
  const sections = (
    node: Rules,
    sources: Array<{ name: string; rules: Rules }>,
    scope: 'edge' | 'tactic',
  ) => (
    <div className="grid gap-5 sm:grid-cols-2 sm:gap-6">
      {(['entryRules', 'exitRules'] as const).map((key) => {
        const inherited = sources.filter((source) => source.rules[key].length > 0)
        const sharedCount = inherited.reduce((total, source) => total + source.rules[key].length, 0)
        const total = node[key].length + sharedCount
        const Heading = scope === 'edge' ? 'h4' : 'h5'
        return (
          <div key={key} className="min-w-0 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <Heading className="text-sm font-medium">{key === 'entryRules' ? 'Entry Rule' : 'Exit Rule'}</Heading>
              <span className="rounded-md bg-muted px-2 py-0.5 text-xs text-muted-foreground tabular-nums">
                {total} total
              </span>
            </div>
            {sharedCount > 0 && (
              <div className="space-y-2 rounded-lg border border-border/50 bg-muted/30 px-3 py-2.5">
                <p className="flex items-center gap-2 text-xs font-medium">
                  <Link2 className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
                  {node[key].length ? 'Also uses shared rules' : 'Uses shared rules'}
                </p>
                <ul className="space-y-1 text-xs text-muted-foreground">
                  {inherited.map((source) => (
                    <li key={source.name} className="flex items-start justify-between gap-3">
                      <span className="min-w-0 break-words">{source.name}</span>
                      <span className="shrink-0 tabular-nums">
                        {source.rules[key].length} {source.rules[key].length === 1 ? 'rule' : 'rules'}
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
            )}
            {node[key].length > 0 && (
              <div className="space-y-2">
                {sharedCount > 0 && <p className="text-xs text-muted-foreground">Rules for this {scope}</p>}
                <ol className="list-decimal space-y-2 pl-5 text-sm leading-6 marker:text-muted-foreground">
                  {node[key].map((rule) => (
                    <li key={rule.id} className="break-words pl-1">
                      {rule.text}
                    </li>
                  ))}
                </ol>
              </div>
            )}
            {total === 0 && (
              <p className="text-sm text-muted-foreground">
                No {key === 'entryRules' ? 'entry' : 'exit'} rules defined yet.
              </p>
            )}
          </div>
        )
      })}
    </div>
  )
  return (
    <div className="space-y-6">
      <section className="space-y-3">
        <div className="space-y-1">
          <h2 className="font-semibold">Shared Playbook Rules</h2>
          <p className="text-sm text-muted-foreground">Apply to every edge and entry tactic in this playbook.</p>
        </div>
        <div className="grid gap-5 md:grid-cols-2">
          {(
            [
              ['Entry Rule', LogIn, book.entryRules],
              ['Exit Rule', LogOut, book.exitRules],
            ] as const
          ).map(([title, Icon, rules]) => (
            <Card key={title} className="min-w-0 gap-0 py-0 shadow-none">
              <h3 className="flex items-center gap-2 border-b border-border/70 bg-muted/35 px-5 py-3.5 text-[15px] font-semibold">
                <Icon className="size-4 text-muted-foreground" aria-hidden />
                {title}
                <span className="ml-auto text-sm font-normal text-muted-foreground tabular-nums">
                  {rules.length}
                </span>
              </h3>
              {rules.length ? (
                <ol className="divide-y divide-border/60 px-5">
                  {rules.map((rule, index) => (
                    <li key={rule.id} className="flex items-start gap-3 py-4 leading-6">
                      <span className="inline-flex size-6 shrink-0 items-center justify-center rounded-md bg-muted text-xs tabular-nums">
                        {index + 1}
                      </span>
                      <span className="min-w-0 break-words">{rule.text}</span>
                    </li>
                  ))}
                </ol>
              ) : (
                <p className="px-5 py-4 text-sm text-muted-foreground">No shared {title.toLowerCase()} defined.</p>
              )}
            </Card>
          ))}
        </div>
      </section>
      {!!book.structure?.length && (
        <section className="space-y-4">
          <h2 className="font-semibold">Edges and Entry Tactics</h2>
          {book.structure.map((edge) => (
            <section key={edge.id} className="overflow-hidden rounded-xl border border-border/70">
              <header className="space-y-1 border-b border-border/60 bg-muted/30 px-4 py-3">
                <h3 className="flex items-center gap-2 font-medium">
                  <Target className="size-4 text-muted-foreground" aria-hidden />
                  {edge.label.name}
                  {(edge.archived || edge.label.archived) && (
                    <span className="text-xs text-muted-foreground">Archived</span>
                  )}
                </h3>
                <p className="text-xs text-muted-foreground">Edge rules are shared by its entry tactics.</p>
              </header>
              <div className="space-y-5 p-4">
                {sections(edge, [playbookSource], 'edge')}
                {edge.tactics.length > 0 && (
                  <div className="space-y-3">
                    <h4 className="text-sm font-medium text-muted-foreground">Entry Tactics</h4>
                    {edge.tactics.map((tactic) => (
                      <section key={tactic.id} className="space-y-4 rounded-lg border border-border/60 bg-background p-4">
                        <h4 className="flex items-center gap-2 text-sm font-semibold">
                          <MousePointer2 className="size-3.5 text-muted-foreground" aria-hidden />
                          {tactic.label.name}
                          {(tactic.archived || tactic.label.archived) && (
                            <span className="text-xs text-muted-foreground">Archived</span>
                          )}
                        </h4>
                        {sections(tactic, [playbookSource, { name: `Edge: ${edge.label.name}`, rules: edge }], 'tactic')}
                      </section>
                    ))}
                  </div>
                )}
              </div>
            </section>
          ))}
        </section>
      )}
      <Guidance book={book} />
    </div>
  )
}

function LinkedTrades({ workspaceId, id }: { workspaceId: string; id: string }) {
  const query = useTrades(workspaceId, { playbookId: id }, 'OPENED_DESC')
  if (query.isError)
    return (
      <div role="alert">
        Could not load trades.{' '}
        <Button variant="outline" onClick={() => void query.refetch()}>
          Retry
        </Button>
      </div>
    )
  if (!query.data) return <p role="status">Loading trades…</p>
  return (
    <div className="space-y-4">
      <h2 className="text-lg font-medium">Linked trades · {query.data.total}</h2>
      {query.data.total ? (
        <TradesTable workspaceId={workspaceId} trades={query.data.items} />
      ) : (
        <p className="text-sm text-muted-foreground">Apply this playbook from Trade Detail in Journal.</p>
      )}
    </div>
  )
}

function Overview({ workspaceId, id }: { workspaceId: string; id: string }) {
  const report = usePlaybookStats(workspaceId)
  if (report.isError)
    return (
      <div role="alert">
        Could not load results.{' '}
        <Button variant="outline" onClick={() => void report.refetch()}>
          Retry
        </Button>
      </div>
    )
  if (!report.data) return <p role="status">Loading results…</p>
  const row = report.data.find((r) => r.playbookId === id)
  return (
    <div className="space-y-6">
      <p className="text-sm text-muted-foreground">All time in this workspace · All playbook versions</p>
      <dl className="grid grid-cols-1 gap-3 sm:grid-cols-3">
        {[
          ['Closed trades in results', row?.closed ?? 0],
          ['Win rate', row?.winRate == null ? '—' : Math.round(Number(row.winRate) * 100) + '%'],
          ['Net P&L', <Pnl key="net" value={row?.net ?? '0'} />],
        ].map(([label, value]) => (
          <div key={String(label)} className="rounded-xl border p-4">
            <dt className="text-sm text-muted-foreground">{label}</dt>
            <dd className="mt-2 text-2xl font-semibold tracking-tight tabular-nums">{value}</dd>
          </div>
        ))}
      </dl>
      {!!row?.edges?.length && (
        <section className="space-y-3">
          <h2 className="text-lg font-semibold">Results by edge and tactic</h2>
          <p className="text-xs text-muted-foreground">
            A trade can appear under several tactics; overall totals count it once. Tactic adherence includes
            shared playbook and edge rules.
          </p>
          <div className="overflow-x-auto rounded-xl border">
            <table className="w-full text-left text-sm tabular-nums">
              <thead className="bg-muted/40">
                <tr>
                  {['Edge / tactic', 'Closed trades', 'Net P&L', 'Win rate', 'Rule adherence'].map(
                    (title) => (
                      <th key={title} className="whitespace-nowrap px-4 py-3 font-medium">
                        {title}
                      </th>
                    ),
                  )}
                </tr>
              </thead>
              <tbody>
                {row.edges
                  .flatMap((edge) => [edge, ...edge.tactics])
                  .map((v) => (
                    <tr key={v.tacticId ?? v.edgeId ?? 'none'} className="border-t">
                      <td className={v.tacticId ? 'py-3 pr-4 pl-8' : 'px-4 py-3 font-medium'}>
                        {v.name}
                        {v.archived ? ' · Inactive' : ''}
                      </td>
                      <td className="px-4 py-3">{v.performance.closed}</td>
                      <td className="px-4 py-3">
                        <Pnl value={v.performance.net} />
                      </td>
                      <td className="px-4 py-3">
                        {v.performance.winRate == null
                          ? '—'
                          : Math.round(Number(v.performance.winRate) * 100) + '%'}
                      </td>
                      <td className="px-4 py-3">
                        {v.overall.followed + v.overall.broken
                          ? Math.round((100 * v.overall.followed) / (v.overall.followed + v.overall.broken)) +
                            '%'
                          : '—'}
                        <span className="ml-2 text-muted-foreground">({v.overallTrades} scored)</span>
                      </td>
                    </tr>
                  ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
      <section>
        <h2 className="mb-1 text-lg font-semibold">Rule adherence</h2>
        <p className="mb-4 text-sm text-muted-foreground">
          Only completed sections count. Rules marked not applicable are excluded.
        </p>
        {(['entry', 'exit', 'overall'] as const).map((key) => {
          const score = row?.[key]
          const total = score ? score.followed + score.broken : 0
          const pct = total && score ? Math.round((100 * score.followed) / total) : 0
          const count = row?.[`${key}Trades`] ?? 0
          return (
            <div key={key} className="flex items-center gap-4 border-t py-4 text-sm tabular-nums">
              <span className="w-16 capitalize">{key}</span>
              <div aria-hidden className="h-1.5 flex-1 overflow-hidden rounded-full bg-muted">
                <div className="h-full rounded-full bg-foreground" style={{ width: pct + '%' }} />
              </div>
              <span className="text-muted-foreground">
                {count} {count === 1 ? 'trade' : 'trades'}
              </span>
              <span className="min-w-24 text-right font-medium">
                {total ? `${score?.followed}/${total} · ${pct}%` : '—'}
              </span>
            </div>
          )
        })}
      </section>
    </div>
  )
}
