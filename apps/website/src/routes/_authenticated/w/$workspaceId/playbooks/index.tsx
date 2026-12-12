import { createFileRoute, Link, useNavigate } from '@tanstack/react-router'
import { BookOpen, Plus } from 'lucide-react'
import { useState } from 'react'
import { PlaybookEditor } from '@/components/playbooks/playbook-editor'
import { Pnl } from '@/components/trades/trade-bits'
import { Button } from '@/components/ui/button'
import { usePlaybooks, usePlaybookStats } from '@/lib/client/trades/playbooks'

export const Route = createFileRoute('/_authenticated/w/$workspaceId/playbooks/')({ component: Library })

function Library() {
  const { workspaceId } = Route.useParams()
  const navigate = useNavigate()
  const [creating, setCreating] = useState(false)
  const [archived, setArchived] = useState(false)
  const catalog = usePlaybooks()
  const report = usePlaybookStats(workspaceId)
  const books = catalog.data?.filter((b) => b.archived === archived)
  const stats = new Map(report.data?.map((row) => [row.playbookId, row]))
  return (
    <div className="space-y-6 pb-10 font-sans sm:px-3">
      {creating && (
        <PlaybookEditor
          onClose={() => setCreating(false)}
          onSaved={(book) =>
            void navigate({ to: '/w/$workspaceId/playbooks/$playbookId', params: { workspaceId, playbookId: book.id } })
          }
        />
      )}
      <header className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">Playbooks</h1>
          <p className="mt-1 text-sm text-muted-foreground">
            Shared across workspaces · All-time results for this workspace
          </p>
        </div>
        <div className="flex gap-2">
          <Button variant="outline" onClick={() => setArchived(!archived)}>
            {archived ? 'Show active' : 'Show archived'}
          </Button>
          <Button onClick={() => setCreating(true)}>
            <Plus />
            New playbook
          </Button>
        </div>
      </header>
      {catalog.isError || report.isError ? (
        <div role="alert">
          Could not refresh playbooks.{' '}
          <Button
            variant="outline"
            onClick={() => {
              void catalog.refetch()
              void report.refetch()
            }}
          >
            Retry
          </Button>
        </div>
      ) : !books || report.isPending ? (
        <p role="status">Loading playbooks…</p>
      ) : !books.length ? (
        <div className="flex flex-col items-center gap-3 rounded-2xl border px-6 py-16 text-center">
          <BookOpen aria-hidden className="size-7 text-muted-foreground" />
          <h2 className="text-lg font-medium">{archived ? 'No archived playbooks' : 'Create your first playbook'}</h2>
          {!archived && (
            <p className="max-w-sm text-sm text-muted-foreground">
              Save your entry and exit rules once. Apply them to trades in Journal to see which rules you followed.
            </p>
          )}
        </div>
      ) : (
        <div className="overflow-x-auto rounded-xl border">
          <table className="w-full text-left text-sm tabular-nums max-sm:block">
            <thead className="max-sm:sr-only bg-muted/40 text-muted-foreground">
              <tr>
                {['Playbook', 'Closed trades', 'Win rate', 'Net P&L'].map((title) => (
                  <th key={title} className="whitespace-nowrap px-4 py-3 text-right font-medium first:text-left">
                    {title}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody className="max-sm:block">
              {books.map((book) => {
                const row = stats.get(book.id)
                return (
                  <tr
                    key={book.id}
                    className="relative border-t hover:bg-muted/30 max-sm:grid max-sm:grid-cols-3 max-sm:gap-2 max-sm:p-3 max-sm:first:border-t-0"
                  >
                    <td className="min-w-40 font-medium max-sm:col-span-full sm:px-4 sm:py-4">
                      <Link
                        className="flex items-center gap-3 after:absolute after:inset-0"
                        to="/w/$workspaceId/playbooks/$playbookId"
                        params={{ workspaceId, playbookId: book.id }}
                      >
                        <BookOpen className="size-4 shrink-0 text-muted-foreground" aria-hidden />
                        <span className="break-words">{book.name}</span>
                      </Link>
                    </td>
                    <td className="sm:px-4 sm:text-right">
                      <span className="block text-xs text-muted-foreground sm:hidden">Closed</span>
                      {row?.closed ?? 0}
                    </td>
                    <td className="sm:px-4 sm:text-right">
                      <span className="block text-xs text-muted-foreground sm:hidden">Win rate</span>
                      {row?.winRate == null ? '—' : Math.round(Number(row.winRate) * 100) + '%'}
                    </td>
                    <td className="whitespace-nowrap text-right sm:px-4">
                      <span className="block text-xs text-muted-foreground sm:hidden">Net P&amp;L</span>
                      <Pnl value={row?.net ?? '0'} />
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  )
}
