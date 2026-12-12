import {
  Archive,
  ArchiveRestore,
  ArrowDown,
  ArrowUp,
  Check,
  Combine,
  CircleAlert,
  LoaderCircle,
  MoreHorizontal,
  MousePointer2,
  Pencil,
  Plus,
  Search,
  Tag,
  Target,
  Trash2,
  X,
  type LucideIcon,
} from 'lucide-react'
import { useId, useRef, useState } from 'react'
import { LabelDot } from '@/components/trades/label-picker'
import { ChoiceField } from '@/components/trades/trade-bits'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Skeleton } from '@/components/ui/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import {
  type JournalLabel,
  labelsOf,
  useArchiveLabel,
  useCreateLabel,
  useDeleteLabel,
  useJournalLabels,
  useMergeLabels,
  useUpdateLabel,
} from '@/lib/client/trades/labels'
import { LABEL_COLORS, type LabelKind, tradeErrorMessage } from '@/lib/client/trades/trades-model'

const KINDS: Array<{
  kind: LabelKind
  title: string
  singular: string
  summary: string
  examples: string[]
  icon: LucideIcon
}> = [
  {
    kind: 'EDGE',
    title: 'Edges',
    singular: 'edge',
    summary: 'What gave the trade an advantage.',
    examples: ['Strong relative volume', 'Clean break of resistance', 'Sector strength'],
    icon: Target,
  },
  {
    kind: 'ENTRY_TACTIC',
    title: 'Entry tactics',
    singular: 'entry tactic',
    summary: 'What triggered your entry.',
    examples: ['Breakout retest', 'Pullback to VWAP', 'Limit at support'],
    icon: MousePointer2,
  },
  {
    kind: 'TAG',
    title: 'Tags',
    singular: 'tag',
    summary: 'Market context you want to find and compare later.',
    examples: ['Earnings', 'Low float', 'Market open'],
    icon: Tag,
  },
  {
    kind: 'MISTAKE',
    title: 'Mistakes',
    singular: 'mistake',
    summary: 'Habits you want to notice and improve.',
    examples: ['Chased the entry', 'Moved my stop', 'Oversized'],
    icon: CircleAlert,
  },
]

const menuClass = 'w-52 font-[Arial,Helvetica,sans-serif] data-open:animate-none data-closed:animate-none'
const dialogClass =
  'max-h-[calc(100dvh-2rem)] w-[calc(100vw-2rem)] overflow-y-auto font-[Arial,Helvetica,sans-serif] data-open:animate-none data-closed:animate-none'

export function JournalLabelsSettings({
  layout = 'grouped',
  searchRef,
}: {
  layout?: 'grouped' | 'tabs'
  searchRef?: React.RefObject<HTMLInputElement | null>
}) {
  const catalog = useJournalLabels()
  if (layout === 'tabs') return <TabbedLabelsManager catalog={catalog} />
  return <LabelList catalog={catalog} searchRef={searchRef} />
}

function LabelList({
  catalog,
  searchRef,
}: {
  catalog: ReturnType<typeof useJournalLabels>
  searchRef?: React.RefObject<HTMLInputElement | null>
}) {
  const [showArchived, setShowArchived] = useState(false)
  const [text, setText] = useState('')
  const [adding, setAdding] = useState<LabelKind | null>(null)
  const create = useCreateLabel()
  const viewport = useRef<HTMLDivElement>(null)
  const choices = useRef<HTMLDivElement>(null)
  const category = KINDS.find((c) => c.kind === adding)
  const name = text.trim().replace(/\s+/g, ' ')
  const term = category ? '' : name.toLocaleLowerCase()
  const labels = catalog.data ?? []
  const archived = labels.filter((label) => label.archived).length
  const groups = KINDS.map((group) => {
    const all = labelsOf(labels, group.kind)
    const active = all.filter((label) => !label.archived)
    const visible = (showArchived ? all : active).filter(
      (label) => label.name.toLocaleLowerCase().includes(term) || label.description.toLocaleLowerCase().includes(term),
    )
    return { ...group, active, visible }
  })
  const matches = groups.some((group) => group.visible.length)
  const unavailable = catalog.isPending || catalog.isError || create.isPending

  function choose(kind: LabelKind | null) {
    if (create.isPending) return
    setAdding(kind)
    if (!kind) setText('')
    create.reset()
    searchRef?.current?.focus()
  }

  function add(kind: LabelKind) {
    if (!name || unavailable) return
    create.mutate(
      { kind, input: { name }, reuse: false },
      {
        onSuccess: (id) => {
          setText('')
          searchRef?.current?.focus()
          requestAnimationFrame(() => {
            viewport.current?.querySelector(`[data-label-id="${id}"]`)?.scrollIntoView({ block: 'nearest' })
          })
        },
      },
    )
  }

  return (
    <>
      <div className="shrink-0 border-b px-4 pt-4 pb-3 sm:px-6">
        <div className="flex items-center gap-2">
          <div className="flex min-w-0 flex-1 items-center gap-2 rounded-lg bg-muted/60 px-3 ring-1 ring-inset ring-border/60 focus-within:ring-foreground/30">
            {category ? (
              <button
                type="button"
                className="flex shrink-0 items-center gap-1 rounded-md bg-background px-2 py-1 text-xs font-medium shadow-xs ring-1 ring-border"
                aria-label="Back to search"
                disabled={create.isPending}
                onClick={() => choose(null)}
              >
                {category.title}
                <X className="size-3" aria-hidden />
              </button>
            ) : (
              <Search className="size-4 shrink-0 text-muted-foreground" aria-hidden />
            )}
            <input
              ref={searchRef}
              aria-label={category ? `New ${category.singular}` : 'Search all labels'}
              placeholder={category ? 'Name…' : 'Find or create a label…'}
              className="h-10 min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-muted-foreground"
              value={text}
              maxLength={category ? 60 : undefined}
              readOnly={create.isPending}
              onChange={(event) => {
                setText(event.target.value)
                if (create.isError || create.isSuccess) create.reset()
                if (!category && viewport.current) viewport.current.scrollTop = 0
              }}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing) return
                if (event.key === 'Escape' && (text || category)) {
                  event.preventDefault()
                  event.stopPropagation()
                  choose(null)
                } else if (event.key === 'Enter') {
                  event.preventDefault()
                  event.stopPropagation()
                  if (category) add(category.kind)
                  else choices.current?.querySelector<HTMLButtonElement>('button:enabled')?.focus()
                }
              }}
            />
            {!category && text && (
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label="Clear search"
                disabled={create.isPending}
                onClick={() => choose(null)}
              >
                <X />
              </Button>
            )}
          </div>
          {category ? (
            <Button type="button" className="h-10" disabled={!name || unavailable} onClick={() => add(category.kind)}>
              {create.isPending ? <LoaderCircle className="animate-spin" /> : <Plus />}Add
            </Button>
          ) : (
            archived > 0 && (
              <Button
                type="button"
                variant={showArchived ? 'secondary' : 'outline'}
                className="h-10 max-sm:w-10 max-sm:px-0"
                aria-pressed={showArchived}
                title={showArchived ? 'Hide archived' : 'Show archived'}
                onClick={() => setShowArchived(!showArchived)}
              >
                <Archive aria-hidden />
                <span className="max-sm:sr-only">Archived ({archived})</span>
              </Button>
            )
          )}
        </div>
        {term && name.length <= 60 && !catalog.isPending && !catalog.isError && (
          <div ref={choices} className="mt-3 flex flex-wrap items-center gap-1.5 text-xs">
            <span className="mr-1 text-muted-foreground">Create as</span>
            {groups.map(({ kind, singular, icon: Icon, active }) => {
              const exists = active.some((label) => label.name.toLocaleLowerCase() === term)
              return (
                <Button
                  key={kind}
                  type="button"
                  variant="outline"
                  size="sm"
                  className="text-xs"
                  title={exists ? 'Already exists' : undefined}
                  disabled={exists || create.isPending}
                  onClick={() => add(kind)}
                >
                  {create.isPending && create.variables.kind === kind ? (
                    <LoaderCircle className="animate-spin" />
                  ) : (
                    <Icon aria-hidden />
                  )}
                  {singular[0].toUpperCase() + singular.slice(1)}
                </Button>
              )
            })}
          </div>
        )}
        {create.isError && (
          <p role="alert" className="mt-2 text-xs text-destructive">
            {tradeErrorMessage(create.error, 'Could not add this label.')}
          </p>
        )}
        <span role="status" className="sr-only">
          {create.isSuccess ? 'Label added.' : ''}
        </span>
      </div>
      <ScrollArea
        viewportRef={viewport}
        className="flex min-h-0 flex-col overflow-hidden [&>[data-slot=scroll-area-viewport]]:overscroll-contain"
      >
        {catalog.isPending ? (
          <div role="status" className="space-y-3 p-5">
            <span className="sr-only">Loading labels…</span>
            {KINDS.map(({ kind }) => (
              <Skeleton key={kind} className="h-9" />
            ))}
          </div>
        ) : catalog.isError ? (
          <div role="alert" className="flex flex-wrap items-center justify-center gap-3 p-6">
            Couldn’t load your labels.
            <Button variant="outline" disabled={catalog.isFetching} onClick={() => void catalog.refetch()}>
              Try again
            </Button>
          </div>
        ) : term && !matches ? (
          <p role="status" className="py-10 text-center text-sm text-muted-foreground">
            No matching labels
          </p>
        ) : (
          <div className="divide-y divide-border/65 px-4 sm:px-6">
            {groups.map(({ kind, title, singular, active, visible, icon: Icon }) => {
              if (term && !visible.length) return null
              return (
                <section key={kind} className="py-2.5">
                  <div className="flex h-8 items-center justify-between gap-2">
                    <h3 className="flex items-center gap-2 text-[13px] font-semibold">
                      <Icon className="size-4 text-muted-foreground" aria-hidden />
                      {title}
                      <span className="text-xs font-normal text-muted-foreground tabular-nums">{visible.length}</span>
                    </h3>
                    {!term && (
                      <Button
                        type="button"
                        size="icon-sm"
                        variant="ghost"
                        className="text-muted-foreground"
                        title={`Add ${singular}`}
                        aria-label={`Add ${singular}`}
                        disabled={create.isPending}
                        onClick={() => choose(kind)}
                      >
                        <Plus aria-hidden />
                      </Button>
                    )}
                  </div>
                  {visible.length > 0 && (
                    <ul aria-label={title}>
                      {visible.map((label) => (
                        <LabelRow key={label.id} label={label} singular={singular} active={active} />
                      ))}
                    </ul>
                  )}
                </section>
              )
            })}
          </div>
        )}
      </ScrollArea>
    </>
  )
}

function TabbedLabelsManager({ catalog }: { catalog: ReturnType<typeof useJournalLabels> }) {
  return (
    <Tabs defaultValue="EDGE" className="min-h-0 flex-1 gap-0">
      <div className="shrink-0 overflow-x-auto px-5 pb-1 sm:px-6">
        <TabsList aria-label="Label categories" className="w-full min-w-max">
          {KINDS.map(({ kind, title }) => (
            <TabsTrigger key={kind} value={kind} className="gap-2 px-3 text-[13px]">
              {title}
              {!catalog.isPending && !catalog.isError && (
                <span className="text-[11px] text-muted-foreground tabular-nums">
                  {labelsOf(catalog.data, kind).filter((label) => !label.archived).length}
                </span>
              )}
            </TabsTrigger>
          ))}
        </TabsList>
      </div>
      {KINDS.map((category) => (
        <TabsContent key={category.kind} value={category.kind} keepMounted className="flex min-h-0 flex-col">
          <LabelCategoryPanel category={category} catalog={catalog} />
        </TabsContent>
      ))}
    </Tabs>
  )
}

function LabelCategoryPanel({
  category,
  catalog,
}: {
  category: (typeof KINDS)[number]
  catalog: ReturnType<typeof useJournalLabels>
}) {
  const { kind, title, singular, summary, examples, icon: Icon } = category
  const id = useId()
  const input = useRef<HTMLInputElement>(null)
  const create = useCreateLabel()
  const [name, setName] = useState('')
  const [search, setSearch] = useState('')
  const [showArchived, setShowArchived] = useState(false)
  const labels = labelsOf(catalog.data, kind)
  const active = labels.filter((label) => !label.archived)
  const archived = labels.length - active.length
  const visible = labels.filter(
    (label) =>
      (showArchived || !label.archived) && label.name.toLocaleLowerCase().includes(search.trim().toLocaleLowerCase()),
  )
  const unavailable = catalog.isPending || catalog.isError

  return (
    <>
      <ScrollArea className="min-h-0 flex-1 overflow-hidden [&>[data-slot=scroll-area-viewport]]:overscroll-contain">
        <div className="space-y-4 px-5 pt-5 pb-3 sm:px-6">
          <div>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-base font-semibold">{title}</h3>
              <span className="text-xs text-muted-foreground">Multiple per trade</span>
            </div>
            <p className="mt-1 text-[13px] leading-5 text-muted-foreground">{summary}</p>
          </div>
          {!unavailable && labels.length > 0 && (
            <div className="flex flex-wrap items-center gap-2">
              <div className="relative min-w-32 flex-1">
                <Search
                  className="pointer-events-none absolute top-2.5 left-3 size-3.5 text-muted-foreground"
                  aria-hidden
                />
                <Input
                  value={search}
                  onChange={(event) => setSearch(event.target.value)}
                  aria-label={`Search ${title.toLowerCase()}`}
                  placeholder={`Search ${title.toLowerCase()}…`}
                  className="h-9 border-border/60 pl-8 text-[13px]"
                />
              </div>
              {archived > 0 && (
                <Button
                  type="button"
                  variant={showArchived ? 'secondary' : 'ghost'}
                  size="sm"
                  className="h-9 gap-1.5 text-xs"
                  aria-pressed={showArchived}
                  onClick={() => setShowArchived(!showArchived)}
                >
                  <Archive className="size-3.5" aria-hidden />
                  {showArchived ? 'Hide archived' : 'Show archived'} ({archived})
                </Button>
              )}
            </div>
          )}
        </div>
        <div className="px-5 pt-1 pb-5 sm:px-6">
          {catalog.isPending ? (
            <div role="status" className="space-y-3 py-3">
              <span className="sr-only">Loading {title.toLowerCase()}…</span>
              {[0, 1, 2].map((row) => (
                <Skeleton key={row} className="h-12 rounded-lg" />
              ))}
            </div>
          ) : catalog.isError ? (
            <div className="flex min-h-48 flex-col items-center justify-center gap-3 text-center">
              <CircleAlert className="size-7 text-muted-foreground" strokeWidth={1.5} aria-hidden />
              <p role="alert" className="text-sm font-medium">
                Unable to load your labels
              </p>
              <Button variant="outline" size="sm" disabled={catalog.isFetching} onClick={() => void catalog.refetch()}>
                {catalog.isFetching ? 'Trying again…' : 'Try again'}
              </Button>
            </div>
          ) : visible.length > 0 ? (
            <ul
              aria-label={title}
              className="divide-y divide-border/60 overflow-hidden rounded-xl border border-border/60"
            >
              {visible.map((label) => (
                <LabelRow key={label.id} label={label} singular={singular} active={active} icon={Icon} />
              ))}
            </ul>
          ) : (
            <div className="flex min-h-52 flex-col items-center justify-center py-5 text-center">
              <div className="mb-4 flex size-12 items-center justify-center rounded-2xl border border-border/70 bg-muted/30">
                <Icon className="size-5 text-muted-foreground" strokeWidth={1.5} aria-hidden />
              </div>
              <h4 className="text-sm font-medium">
                {search.trim()
                  ? 'No matching labels'
                  : `No ${archived > 0 && !showArchived ? 'active ' : ''}${title.toLowerCase()} yet`}
              </h4>
              <p className="mt-1.5 max-w-72 text-[13px] leading-5 text-muted-foreground">
                {search.trim()
                  ? 'Try a different name, or clear your search.'
                  : archived > 0
                    ? 'Show archived labels to restore one, or add a new one below.'
                    : `Add your first ${singular} below, or start with an example.`}
              </p>
              {search.trim() ? (
                <Button type="button" variant="ghost" size="sm" className="mt-3" onClick={() => setSearch('')}>
                  Clear search
                </Button>
              ) : (
                archived === 0 && (
                  <div className="mt-4 flex flex-wrap justify-center gap-2">
                    {examples.map((example) => (
                      <Button
                        key={example}
                        type="button"
                        variant="outline"
                        size="sm"
                        className="h-7 rounded-full px-2.5 text-xs font-normal text-muted-foreground shadow-none"
                        onClick={() => {
                          setName(example)
                          create.reset()
                          input.current?.focus()
                        }}
                      >
                        {example}
                      </Button>
                    ))}
                  </div>
                )
              )}
            </div>
          )}
        </div>
      </ScrollArea>
      <form
        className="shrink-0 space-y-2 border-t border-border/60 px-5 py-4 sm:px-6"
        onSubmit={(event) => {
          event.preventDefault()
          if (!name.trim() || create.isPending || unavailable) return
          create.mutate(
            { kind, input: { name }, reuse: false },
            {
              onSuccess: () => {
                setName('')
                setSearch('')
              },
            },
          )
        }}
      >
        <div className="flex gap-2">
          <Label htmlFor={`${id}-new`} className="sr-only">
            New {singular}
          </Label>
          <Input
            ref={input}
            id={`${id}-new`}
            value={name}
            maxLength={60}
            placeholder={`Name your ${singular}…`}
            disabled={create.isPending || unavailable}
            onChange={(event) => {
              setName(event.target.value)
              if (create.isError) create.reset()
            }}
            className="h-9 min-w-0 flex-1 border-border/70 text-[13px]"
          />
          <Button
            type="submit"
            size="sm"
            className="h-9 gap-1.5 px-3"
            disabled={!name.trim() || create.isPending || unavailable}
          >
            {create.isPending ? (
              <LoaderCircle className="size-3.5 animate-spin motion-reduce:animate-none" aria-hidden />
            ) : (
              <Plus className="size-3.5" aria-hidden />
            )}
            Add {singular}
          </Button>
        </div>
        {create.isError && (
          <p role="alert" className="text-xs text-destructive">
            {tradeErrorMessage(create.error, `Could not add that ${singular}.`)}
          </p>
        )}
        <span role="status" className="sr-only">
          {create.isSuccess ? 'Label added.' : ''}
        </span>
      </form>
    </>
  )
}

function RenameLabel({ label, onClose }: { label: JournalLabel; onClose: () => void }) {
  const [name, setName] = useState(label.name)
  const update = useUpdateLabel()
  return (
    <form
      className="py-1.5 sm:pl-6"
      onKeyDown={(event) => {
        if (event.key === 'Escape' && !event.nativeEvent.isComposing) {
          event.preventDefault()
          event.stopPropagation()
          if (!update.isPending) onClose()
        }
      }}
      onSubmit={(event) => {
        event.preventDefault()
        event.stopPropagation()
        if (!name.trim() || update.isPending) return
        if (name.trim() === label.name) return onClose()
        update.mutate(
          {
            id: label.id,
            input: { name, description: label.description, color: label.color, position: label.position },
          },
          { onSuccess: onClose },
        )
      }}
    >
      <div className="flex items-center gap-1.5">
        <Input
          autoFocus
          aria-label={`Rename ${label.name}`}
          value={name}
          maxLength={60}
          readOnly={update.isPending}
          onFocus={(event) => event.currentTarget.select()}
          onChange={(event) => {
            setName(event.target.value)
            if (update.isError) update.reset()
          }}
        />
        <Button type="submit" size="icon-sm" aria-label="Save name" disabled={update.isPending || !name.trim()}>
          {update.isPending ? <LoaderCircle className="animate-spin" /> : <Check />}
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          disabled={update.isPending}
          aria-label="Cancel rename"
          onClick={onClose}
        >
          <X />
        </Button>
      </div>
      {update.isError && (
        <p role="alert" className="mt-2 text-xs text-destructive">
          {tradeErrorMessage(update.error, 'Could not rename this label.')}
        </p>
      )}
    </form>
  )
}

function LabelRow({
  label,
  singular,
  active,
  icon: Icon,
}: {
  label: JournalLabel
  singular: string
  active: JournalLabel[]
  icon?: LucideIcon
}) {
  const archive = useArchiveLabel()
  const update = useUpdateLabel()
  const [renaming, setRenaming] = useState(false)
  const nameButton = useRef<HTMLButtonElement>(null)
  const [dialog, setDialog] = useState<'edit' | 'merge' | 'delete' | null>(null)
  const index = active.findIndex((l) => l.id === label.id)
  const move = (offset: number) => {
    const other = active[index + offset]
    if (!other) return
    const input = (l: JournalLabel, position: number) => ({
      name: l.name,
      description: l.description,
      color: l.color,
      position,
    })
    void Promise.all([
      update.mutateAsync({ id: label.id, input: input(label, other.position) }),
      update.mutateAsync({ id: other.id, input: input(other, label.position) }),
    ])
  }
  const error = archive.error ?? update.error
  const usage =
    `${label.tradeCount} ${label.tradeCount === 1 ? 'trade' : 'trades'}` +
    (label.playbookCount > 0 ? ` · ${label.playbookCount} ${label.playbookCount === 1 ? 'playbook' : 'playbooks'}` : '')
  const archiveAction = label.archived ? 'Restore' : 'Archive'
  if (renaming)
    return (
      <li>
        <RenameLabel
          label={label}
          onClose={() => {
            setRenaming(false)
            requestAnimationFrame(() => nameButton.current?.focus())
          }}
        />
      </li>
    )

  return (
    <li
      data-label-id={label.id}
      className={
        Icon ? 'px-4 py-3 sm:px-5' : 'group/row -mx-1.5 rounded-lg px-1.5 hover:bg-muted/55 focus-within:bg-muted/55'
      }
    >
      <div className={Icon ? 'flex items-center gap-3' : 'flex items-center gap-1'}>
        {Icon ? (
          <>
            <Icon className="size-4 shrink-0 text-muted-foreground" strokeWidth={1.5} aria-hidden />
            <div className="min-w-0 flex-1">
              <p className="flex items-center gap-2 text-sm font-medium">
                <span className="truncate">{label.name}</span>
                {label.archived && (
                  <Badge variant="outline" className="font-normal">
                    Archived
                  </Badge>
                )}
              </p>
              {label.description && (
                <p className="mt-0.5 truncate text-xs text-muted-foreground">{label.description}</p>
              )}
            </div>
            <span className="shrink-0 text-xs text-muted-foreground tabular-nums">{usage}</span>
          </>
        ) : (
          <>
            <button
              type="button"
              ref={nameButton}
              title={`Rename ${label.name}`}
              aria-label={`Rename ${label.name}`}
              disabled={archive.isPending}
              className="group/name flex min-h-10 min-w-0 flex-1 items-center gap-2 rounded-md py-1.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring sm:pl-6"
              onClick={() => setRenaming(true)}
            >
              {label.color && <LabelDot color={label.color} />}
              <span className="min-w-0 flex-1">
                <span className="flex min-w-0 items-center gap-1.5 text-sm">
                  <span className="truncate">{label.name}</span>
                  {label.archived && (
                    <Badge variant="outline" className="text-[11px] font-normal">
                      Archived
                    </Badge>
                  )}
                  <Pencil
                    className="size-3 shrink-0 text-muted-foreground opacity-0 group-hover/name:opacity-100 group-focus-visible/name:opacity-100"
                    aria-hidden
                  />
                </span>
                {label.description && (
                  <span className="block truncate text-xs text-muted-foreground">{label.description}</span>
                )}
                <span className="block text-xs text-muted-foreground tabular-nums sm:hidden">{usage}</span>
              </span>
            </button>
            <span className="hidden shrink-0 text-xs text-muted-foreground tabular-nums sm:block">{usage}</span>
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              className="text-muted-foreground [@media(hover:hover)]:opacity-0 group-hover/row:opacity-100 group-focus-within/row:opacity-100"
              title={archiveAction}
              aria-label={`${archiveAction} ${label.name}`}
              disabled={archive.isPending}
              onClick={() => archive.mutate({ id: label.id, archived: !label.archived })}
            >
              {archive.isPending ? (
                <LoaderCircle className="animate-spin" />
              ) : label.archived ? (
                <ArchiveRestore />
              ) : (
                <Archive />
              )}
            </Button>
          </>
        )}
        <DropdownMenu>
          <DropdownMenuTrigger
            aria-label={`Actions for ${label.name}`}
            render={<Button variant="ghost" size="icon-sm" />}
            className="shrink-0 text-muted-foreground"
          >
            <MoreHorizontal className="size-4" aria-hidden />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className={menuClass}>
            <DropdownMenuGroup>
              <DropdownMenuItem className="min-h-9 gap-2.5 px-2" onClick={() => setDialog('edit')}>
                <Pencil className="size-4" aria-hidden />
                Edit
              </DropdownMenuItem>
              {!label.archived && (
                <>
                  <DropdownMenuItem className="min-h-9 gap-2.5 px-2" disabled={index <= 0} onClick={() => move(-1)}>
                    <ArrowUp className="size-4" aria-hidden />
                    Move up
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    className="min-h-9 gap-2.5 px-2"
                    disabled={index < 0 || index >= active.length - 1}
                    onClick={() => move(1)}
                  >
                    <ArrowDown className="size-4" aria-hidden />
                    Move down
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    className="min-h-9 gap-2.5 px-2"
                    disabled={active.length < 2}
                    onClick={() => setDialog('merge')}
                  >
                    <Combine className="size-4" aria-hidden />
                    Merge into…
                  </DropdownMenuItem>
                </>
              )}
              {Icon && (
                <DropdownMenuItem
                  className="min-h-9 gap-2.5 px-2"
                  disabled={archive.isPending}
                  onClick={() => archive.mutate({ id: label.id, archived: !label.archived })}
                >
                  {label.archived ? (
                    <ArchiveRestore className="size-4" aria-hidden />
                  ) : (
                    <Archive className="size-4" aria-hidden />
                  )}
                  {label.archived ? 'Unarchive' : 'Archive'}
                </DropdownMenuItem>
              )}
              <DropdownMenuSeparator />
              <DropdownMenuItem
                variant="destructive"
                disabled={label.tradeCount > 0 || label.playbookCount > 0}
                className="min-h-9 gap-2.5 px-2"
                onClick={() => setDialog('delete')}
              >
                <Trash2 className="size-4" aria-hidden />
                <span>
                  Delete
                  {(label.tradeCount > 0 || label.playbookCount > 0) && (
                    <span className="block text-xs font-normal">In use; archive or merge it instead</span>
                  )}
                </span>
              </DropdownMenuItem>
            </DropdownMenuGroup>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      {error && (
        <p role="alert" className="mt-2 text-sm text-destructive">
          {tradeErrorMessage(error, 'Could not change that label.')}
        </p>
      )}
      {dialog === 'edit' && <EditDialog label={label} onClose={() => setDialog(null)} />}
      {dialog === 'merge' && (
        <MergeDialog
          label={label}
          singular={singular}
          targets={active.filter((l) => l.id !== label.id)}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === 'delete' && <DeleteDialog label={label} onClose={() => setDialog(null)} />}
    </li>
  )
}

function EditDialog({ label, onClose }: { label: JournalLabel; onClose: () => void }) {
  const id = useId()
  const update = useUpdateLabel()
  const [name, setName] = useState(label.name)
  const [description, setDescription] = useState(label.description)
  const [color, setColor] = useState(label.color)

  return (
    <Dialog open onOpenChange={(open) => !open && !update.isPending && onClose()}>
      <DialogContent className={`${dialogClass} sm:max-w-md`}>
        <DialogHeader>
          <DialogTitle>Edit label</DialogTitle>
          <DialogDescription>Changes show on every trade with this label.</DialogDescription>
        </DialogHeader>
        <form
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault()
            if (!name.trim() || update.isPending) return
            update.mutate(
              { id: label.id, input: { name, description, color, position: label.position } },
              { onSuccess: onClose },
            )
          }}
        >
          <div className="flex flex-col gap-1.5">
            <Label htmlFor={`${id}-name`}>Name</Label>
            <Input
              id={`${id}-name`}
              value={name}
              maxLength={60}
              required
              onChange={(e) => setName(e.target.value)}
              className="h-9"
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor={`${id}-description`}>Description</Label>
            <textarea
              id={`${id}-description`}
              value={description}
              maxLength={2000}
              rows={3}
              placeholder="What it is and when it applies"
              onChange={(e) => setDescription(e.target.value)}
              className="w-full rounded-lg border border-input bg-transparent px-2.5 py-2 text-sm outline-none placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 dark:bg-input/30"
            />
          </div>
          <fieldset className="space-y-2">
            <legend className="text-sm font-medium">Colour</legend>
            <div className="flex flex-wrap gap-2">
              {[null, ...LABEL_COLORS].map((swatch) => (
                <button
                  key={swatch ?? 'none'}
                  type="button"
                  aria-label={swatch ?? 'No colour'}
                  aria-pressed={color === swatch}
                  onClick={() => setColor(swatch)}
                  className="flex size-7 items-center justify-center rounded-full ring-offset-2 ring-offset-background outline-none focus-visible:ring-2 focus-visible:ring-ring aria-pressed:ring-2 aria-pressed:ring-foreground"
                >
                  <span
                    className="size-5 rounded-full border border-border bg-muted"
                    style={swatch ? { backgroundColor: swatch, borderColor: swatch } : undefined}
                  />
                </button>
              ))}
            </div>
          </fieldset>
          {update.isError && (
            <p role="alert" className="text-sm text-destructive">
              {tradeErrorMessage(update.error, 'Could not save the label.')}
            </p>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" disabled={update.isPending} onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" disabled={!name.trim() || update.isPending}>
              {update.isPending && <LoaderCircle className="animate-spin" aria-hidden />}
              Save
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function MergeDialog({
  label,
  singular,
  targets,
  onClose,
}: {
  label: JournalLabel
  singular: string
  targets: JournalLabel[]
  onClose: () => void
}) {
  const id = useId()
  const merge = useMergeLabels()
  const [into, setInto] = useState(targets[0]?.id ?? '')
  const target = targets.find((t) => t.id === into)

  return (
    <AlertDialog open onOpenChange={(open) => !open && !merge.isPending && onClose()}>
      <AlertDialogContent className={dialogClass}>
        <AlertDialogHeader>
          <AlertDialogTitle className="font-[Arial,Helvetica,sans-serif]">Merge “{label.name}”</AlertDialogTitle>
          <AlertDialogDescription className="leading-relaxed break-words">
            This moves {label.tradeCount} {label.tradeCount === 1 ? 'trade' : 'trades'} and updates the defaults
            in {label.playbookCount} {label.playbookCount === 1 ? 'playbook' : 'playbooks'} to the {singular} you
            choose. Saved trade checklists keep their original text. “{label.name}” is then deleted. This cannot
            be undone.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <ChoiceField
          id={`${id}-into`}
          label="Merge into"
          className="h-9 w-full bg-background text-sm"
          value={into}
          onChange={setInto}
          choices={targets.map((t) => ({ value: t.id, label: t.name }))}
        />
        {merge.isError && (
          <p role="alert" className="text-sm text-destructive">
            {tradeErrorMessage(merge.error, 'Could not merge those labels.')}
          </p>
        )}
        <AlertDialogFooter>
          <AlertDialogCancel disabled={merge.isPending}>Cancel</AlertDialogCancel>
          <AlertDialogAction
            disabled={!target || merge.isPending}
            onClick={() => {
              if (target) merge.mutate({ fromId: label.id, intoId: target.id }, { onSuccess: onClose })
            }}
          >
            {merge.isPending && <LoaderCircle className="size-4 animate-spin" aria-hidden />}
            {target ? `Merge into “${target.name}”` : 'Merge'}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}

function DeleteDialog({ label, onClose }: { label: JournalLabel; onClose: () => void }) {
  const remove = useDeleteLabel()
  return (
    <AlertDialog open onOpenChange={(open) => !open && !remove.isPending && onClose()}>
      <AlertDialogContent className={dialogClass}>
        <AlertDialogHeader>
          <AlertDialogTitle className="font-[Arial,Helvetica,sans-serif]">Delete “{label.name}”?</AlertDialogTitle>
          <AlertDialogDescription>No trade uses it. This cannot be undone.</AlertDialogDescription>
        </AlertDialogHeader>
        {remove.isError && (
          <p role="alert" className="text-sm text-destructive">
            {tradeErrorMessage(remove.error, 'Could not delete the label.')}
          </p>
        )}
        <AlertDialogFooter>
          <AlertDialogCancel disabled={remove.isPending}>Cancel</AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            disabled={remove.isPending}
            onClick={() => remove.mutate(label.id, { onSuccess: onClose })}
          >
            {remove.isPending && <LoaderCircle className="size-4 animate-spin" aria-hidden />}
            Delete
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
