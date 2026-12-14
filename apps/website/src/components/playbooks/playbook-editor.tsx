import { useBlocker } from '@tanstack/react-router'
import { useIsMutating } from '@tanstack/react-query'
import {
  Archive,
  ArchiveRestore,
  ArrowDown,
  ArrowUp,
  BookOpen,
  ChevronDown,
  Ellipsis,
  Info,
  Plus,
  Trash2,
} from 'lucide-react'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { LabelSelect } from '@/components/trades/label-picker'
import { PlaybookNotes } from '@/components/trades/trade-note-editor'
import { Button } from '@/components/ui/button'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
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
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Input } from '@/components/ui/input'
import { Popover, PopoverContent, PopoverTitle } from '@/components/ui/popover'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Switch } from '@/components/ui/switch'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import { createNoteDocument, noteDocumentError, noteText } from '@/lib/client/trades/note-document'
import {
  definitionKey,
  type Edge,
  type Playbook,
  type Rule,
  type Tactic,
  useWritePlaybook,
} from '@/lib/client/trades/playbooks'
import { type LabelKind, tradeErrorMessage } from '@/lib/client/trades/trades-model'
import { TRADES_KEY } from '@/lib/client/trades/trades'

function useEditorMotion() {
  const viewport = useRef<HTMLDivElement>(null)
  const frame = useRef(0)
  const highlight = useRef<Animation | null>(null)
  function cancel() {
    cancelAnimationFrame(frame.current)
  }
  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current)
      highlight.current?.cancel()
    },
    [],
  )

  function follow(update: () => void) {
    cancel()
    const until = performance.now() + 240
    const tick = () => {
      update()
      if (performance.now() < until) frame.current = requestAnimationFrame(tick)
    }
    frame.current = requestAnimationFrame(tick)
  }

  function anchor(header: HTMLElement | null) {
    if (!header) return
    const top = header.getBoundingClientRect().top
    follow(() => {
      if (viewport.current && header.isConnected) {
        viewport.current.scrollTop += header.getBoundingClientRect().top - top
      }
    })
  }

  function reveal(id: string, select = false, flash = false) {
    let focused = false
    follow(() => {
      const input = document.getElementById(id) as HTMLInputElement | null
      if (!input || !viewport.current) return
      if (!focused) {
        input.focus({ preventScroll: true })
        if (select) input.select()
        if (flash && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
          highlight.current?.cancel()
          highlight.current =
            input.animate?.([{ backgroundColor: 'var(--accent)' }, { backgroundColor: 'transparent' }], {
              duration: 800,
              easing: 'ease-out',
            }) ?? null
          void highlight.current?.finished.catch(() => {})
        }
        focused = true
      }
      const bounds = viewport.current.getBoundingClientRect()
      const rect = input.getBoundingClientRect()
      if (rect.top < bounds.top + 12) viewport.current.scrollTop += rect.top - bounds.top - 12
      else if (rect.bottom > bounds.bottom - 12)
        viewport.current.scrollTop += rect.bottom - bounds.bottom + 12
    })
  }

  return { viewport, cancel, anchor, reveal }
}

function RuleList({
  title,
  rules,
  change,
  targets = [],
  shared = false,
  inherited = [],
  shareTarget = 'playbook',
  promote,
  onMove,
  reveal,
}: {
  title: string
  rules: Rule[]
  change: (rules: Rule[]) => void
  targets?: Array<{ id: string; name: string }>
  shared?: boolean
  inherited?: Rule[]
  shareTarget?: string
  promote?: { id: string; label: string }
  onMove?: (rule: Rule, target: string) => void
  reveal: (id: string) => void
}) {
  const label = title.endsWith('Entry') ? 'Entry' : 'Exit'
  const [choosingFor, setChoosingFor] = useState<string | null>(null)
  const movedRule = useRef<string | null>(null)
  function move(index: number, offset: number) {
    const next = [...rules]
    const [rule] = next.splice(index, 1)
    next.splice(index + offset, 0, rule)
    change(next)
    reveal(rule.id)
  }

  return (
    <section className="space-y-2">
      <div className="flex items-center justify-between gap-3">
        <h3 className="text-sm font-medium">{label} Rule</h3>
        <Button
          variant="ghost"
          size="sm"
          type="button"
          className="text-muted-foreground hover:text-foreground"
          aria-label={`Add ${title.toLowerCase()} rule`}
          disabled={rules.length + inherited.length >= 50}
          onClick={() => {
            const id = crypto.randomUUID()
            change([...rules, { id, text: '' }])
            reveal(id)
          }}
        >
          <Plus aria-hidden />
          Add rule
        </Button>
      </div>
      {inherited.length > 0 && (
        <Collapsible className="rounded-lg bg-muted/40 px-2.5 py-1.5">
          <CollapsibleTrigger
            type="button"
            className="group flex w-full items-center gap-1.5 text-left text-xs text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/40"
          >
            <ChevronDown
              className="size-3.5 shrink-0 transition-transform duration-180 group-data-panel-open:rotate-180 motion-reduce:transition-none"
              aria-hidden
            />
            {inherited.length} shared {label.toLowerCase()}{' '}
            {inherited.length === 1 ? 'rule applies' : 'rules apply'}
          </CollapsibleTrigger>
          <CollapsibleContent className="h-(--collapsible-panel-height) overflow-hidden transition-[height] duration-180 ease-out data-starting-style:h-0 data-ending-style:h-0 motion-reduce:transition-none">
            <ol className="list-decimal space-y-1 py-2 pl-6 text-xs leading-relaxed text-muted-foreground">
              {inherited.map((rule) => (
                <li key={rule.id} className="break-words">
                  {rule.text || 'Untitled rule'}
                </li>
              ))}
            </ol>
          </CollapsibleContent>
        </Collapsible>
      )}
      {rules.map((rule, i) => (
        <div className="space-y-2" key={rule.id}>
          <div className="flex flex-wrap items-center gap-1 sm:flex-nowrap">
            <span className="w-5 text-xs tabular-nums text-muted-foreground">{i + 1}.</span>
            <Input
              id={rule.id}
              className="min-w-0 flex-[1_1_calc(100%-2rem)] sm:flex-1"
              aria-label={`${title} rule ${i + 1}`}
              required
              maxLength={500}
              value={rule.text}
              placeholder={
                title.endsWith('Entry')
                  ? 'Wait for a candle close above the range'
                  : 'Exit on a break below support'
              }
              onChange={(event) =>
                change(rules.map((r) => (r === rule ? { ...r, text: event.target.value } : r)))
              }
            />
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label={`Move ${title} rule ${i + 1} up`}
              disabled={!i}
              onClick={() => move(i, -1)}
            >
              <ArrowUp />
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label={`Move ${title} rule ${i + 1} down`}
              disabled={i === rules.length - 1}
              onClick={() => move(i, 1)}
            >
              <ArrowDown />
            </Button>
            {onMove && targets.length > 0 && (
              <Popover
                open={choosingFor === rule.id}
                onOpenChange={(open) => {
                  if (!open) setChoosingFor(null)
                }}
              >
                <label
                  htmlFor={`shared-${rule.id}`}
                  className="flex h-8 shrink-0 cursor-pointer items-center gap-2 px-2 text-xs text-muted-foreground"
                >
                  <Switch
                    id={`shared-${rule.id}`}
                    size="sm"
                    checked={shared}
                    className="motion-reduce:transition-none [&_[data-slot=switch-thumb]]:motion-reduce:transition-none"
                    aria-label={`${title} rule ${i + 1}: shared`}
                    onCheckedChange={(checked) => {
                      if (checked) onMove(rule, shareTarget)
                      else if (targets.length === 1) onMove(rule, targets[0].id)
                      else {
                        movedRule.current = null
                        setChoosingFor(rule.id)
                      }
                    }}
                  />
                  Shared
                </label>
                <PopoverContent
                  anchor={() => document.getElementById(`shared-${rule.id}`)}
                  align="end"
                  className="w-64 max-w-[calc(100vw-2rem)] motion-reduce:animate-none"
                  finalFocus={() =>
                    document.getElementById(movedRule.current === rule.id ? rule.id : `shared-${rule.id}`)
                  }
                >
                  <PopoverTitle className="text-xs">Choose where this rule applies</PopoverTitle>
                  <div className="max-h-48 overflow-y-auto">
                    {targets.map((target) => (
                      <Button
                        key={target.id}
                        type="button"
                        variant="ghost"
                        size="sm"
                        className="h-auto min-h-8 w-full justify-start whitespace-normal break-words text-left"
                        onClick={() => {
                          movedRule.current = rule.id
                          setChoosingFor(null)
                          onMove(rule, target.id)
                        }}
                      >
                        {target.name}
                      </Button>
                    ))}
                  </div>
                  <Button type="button" variant="outline" size="sm" onClick={() => setChoosingFor(null)}>
                    Keep shared
                  </Button>
                </PopoverContent>
              </Popover>
            )}
            {promote && onMove && (
              <DropdownMenu>
                <DropdownMenuTrigger
                  render={<Button type="button" variant="ghost" size="icon-sm" />}
                  aria-label={`Sharing options for ${title} rule ${i + 1}`}
                >
                  <Ellipsis aria-hidden />
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem onClick={() => onMove(rule, promote.id)}>
                    {promote.label}
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            )}
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label={`Remove ${title} rule ${i + 1}`}
              onClick={() => change(rules.filter((r) => r !== rule))}
            >
              <Trash2 />
            </Button>
          </div>
        </div>
      ))}
    </section>
  )
}

export function Guidance({ book, collapsible = false }: { book: Playbook; collapsible?: boolean }) {
  const [error, setError] = useState('')
  if (!noteText(book.notes).trim()) return null
  const notes = error ? (
    <p role="alert">{error}</p>
  ) : (
    <PlaybookNotes
      key={book.id + book.version}
      initialValue={book.notes}
      disabled
      onChange={() => {}}
      onError={setError}
    />
  )

  if (collapsible) {
    return (
      <Collapsible className="rounded-xl border border-border/70 bg-muted/30">
        <CollapsibleTrigger
          type="button"
          className="group flex w-full cursor-pointer items-center gap-2.5 rounded-xl px-4 py-3 text-left text-sm font-medium transition-colors hover:bg-muted/60 focus-visible:outline-2 focus-visible:outline-ring"
        >
          <BookOpen className="size-4 text-muted-foreground" aria-hidden />
          Playbook guidance
          <ChevronDown
            aria-hidden
            className="ml-auto size-4 text-muted-foreground transition-transform duration-200 ease-out group-data-panel-open:rotate-180 motion-reduce:transition-none"
          />
        </CollapsibleTrigger>
        <CollapsibleContent className="h-(--collapsible-panel-height) overflow-hidden transition-[height] duration-200 ease-out data-starting-style:h-0 data-ending-style:h-0 motion-reduce:transition-none">
          <div className="mx-4 border-t border-border/70 py-4">
            {notes}
          </div>
        </CollapsibleContent>
      </Collapsible>
    )
  }

  return (
    <section className="min-w-0 max-w-3xl overflow-hidden rounded-xl border border-border/70 bg-background">
      <header className="flex items-center gap-2.5 border-b border-border/60 bg-muted/30 px-5 py-3.5">
        <BookOpen className="size-4 shrink-0 text-muted-foreground" aria-hidden />
        <h2 className="text-sm font-semibold">Playbook Notes</h2>
      </header>
      <div className="px-5 py-5 sm:px-6">{notes}</div>
    </section>
  )
}

type Section = 'entryRules' | 'exitRules'

function editRules(
  book: Playbook,
  owner: string,
  section: Section,
  change: (rules: Rule[]) => Rule[],
): Playbook {
  if (owner === 'playbook') return { ...book, [section]: change(book[section]) }
  return {
    ...book,
    structure: book.structure?.map((edge) =>
      edge.id === owner
        ? { ...edge, [section]: change(edge[section]) }
        : {
            ...edge,
            tactics: edge.tactics.map((tactic) =>
              tactic.id === owner ? { ...tactic, [section]: change(tactic[section]) } : tactic,
            ),
          },
    ),
  }
}

function SetupCard({
  value,
  kind,
  saved,
  open,
  onOpenChange,
  change,
  remove,
  up,
  down,
  summary,
  onError,
  children,
}: {
  value: Tactic
  kind: 'EDGE' | 'ENTRY_TACTIC'
  saved: boolean
  open: boolean
  onOpenChange: (open: boolean) => void
  change: (value: Partial<Tactic>) => void
  remove: () => void
  up?: () => void
  down?: () => void
  summary: string
  onError: (message: string | null) => void
  children: ReactNode
}) {
  const name = value.label.name || (kind === 'EDGE' ? 'New edge' : 'New entry tactic')
  return (
    <Collapsible
      open={open}
      onOpenChange={onOpenChange}
      className="overflow-hidden rounded-xl border border-border/70"
    >
      <div
        id={'card-' + value.id}
        className={'flex min-h-14 items-center gap-1 px-2 py-2 ' + (open ? 'bg-muted/40' : '')}
      >
        <CollapsibleTrigger
          type="button"
          aria-label={(open ? 'Collapse ' : 'Expand ') + name}
          className={
            'group flex min-w-0 items-center gap-2 rounded-md text-left outline-none hover:bg-muted/40 focus-visible:ring-2 focus-visible:ring-ring/40 ' +
            (open ? 'size-8 shrink-0 justify-center' : 'flex-1 p-1.5')
          }
        >
          <ChevronDown
            className="size-4 shrink-0 text-muted-foreground transition-transform duration-180 group-data-panel-open:rotate-180 motion-reduce:transition-none"
            aria-hidden
          />
          {!open && (
            <span className="min-w-0 flex-1">
              <span className="block break-words text-sm font-medium">{name}</span>
              <span className="block text-xs text-muted-foreground">{summary}</span>
            </span>
          )}
        </CollapsibleTrigger>
        {open && (
          <LabelSelect
            id={value.id}
            kind={kind}
            value={value.label.id ? value.label : null}
            placeholder={kind === 'EDGE' ? 'Choose an edge' : 'Choose an entry tactic'}
            onChange={(label) => change({ label })}
            onError={onError}
          />
        )}
        {value.archived && <span className="px-1 text-xs text-muted-foreground">Archived</span>}
        <DropdownMenu>
          <DropdownMenuTrigger
            render={<Button variant="ghost" size="icon-sm" />}
            aria-label={'Actions for ' + name}
            className="shrink-0 text-muted-foreground"
          >
            <Ellipsis aria-hidden />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="w-40 motion-reduce:animate-none">
            {up && (
              <DropdownMenuItem onClick={up}>
                <ArrowUp />
                Move up
              </DropdownMenuItem>
            )}
            {down && (
              <DropdownMenuItem onClick={down}>
                <ArrowDown />
                Move down
              </DropdownMenuItem>
            )}
            {saved && (
              <DropdownMenuItem onClick={() => change({ archived: !value.archived })}>
                {value.archived ? <ArchiveRestore /> : <Archive />}
                {value.archived ? 'Restore' : 'Archive'}
              </DropdownMenuItem>
            )}
            <DropdownMenuItem
              variant="destructive"
              onClick={() => {
                if (
                  !saved ||
                  window.confirm(
                    'Delete ' +
                      name +
                      (kind === 'EDGE' ? ' and its tactics' : '') +
                      ' from this playbook? Past trade reviews stay unchanged.',
                  )
                )
                  remove()
              }}
            >
              <Trash2 />
              Delete
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      <CollapsibleContent className="h-(--collapsible-panel-height) overflow-hidden transition-[height] duration-180 ease-[cubic-bezier(0.23,1,0.32,1)] data-starting-style:h-0 data-ending-style:h-0 motion-reduce:transition-none">
        <div className="space-y-4 border-t border-border/60 p-3 sm:p-3.5">{children}</div>
      </CollapsibleContent>
    </Collapsible>
  )
}

function structureError(book: Playbook) {
  const edges = book.structure ?? []
  const all = [
    ...book.entryRules,
    ...book.exitRules,
    ...edges.flatMap((e) => [
      ...e.entryRules,
      ...e.exitRules,
      ...e.tactics.flatMap((t) => [...t.entryRules, ...t.exitRules]),
    ]),
  ]
  if (all.some((rule) => !rule.text.trim())) return 'Fill in or remove blank rules.'
  if (edges.some((e) => !e.label.id || e.tactics.some((t) => !t.label.id)))
    return 'Choose a label for each edge and entry tactic.'
  const active = edges.filter((e) => !e.archived)
  if (new Set(active.map((e) => e.label.id)).size !== active.length) return 'Use each active edge once.'
  for (const edge of active) {
    const tactics = edge.tactics.filter((t) => !t.archived)
    if (new Set(tactics.map((t) => t.label.id)).size !== tactics.length)
      return 'Use each active tactic once within an edge.'
    for (const section of ['entryRules', 'exitRules'] as const) {
      if (
        book[section].length + edge[section].length > 50 ||
        tactics.some((t) => book[section].length + edge[section].length + t[section].length > 50)
      )
        return 'Use at most 50 rules per section, including shared rules.'
    }
  }
  return ''
}

export function PlaybookEditor({
  current,
  onClose,
  onSaved,
}: {
  current?: Playbook
  onClose: () => void
  onSaved: (book: Playbook) => void
}) {
  const [base, setBase] = useState<Playbook>(
    () =>
      current ?? {
        id: crypto.randomUUID(),
        name: '',
        version: 0,
        archived: false,
        edges: [],
        entryTactics: [],
        entryRules: [],
        exitRules: [],
        structure: [],
        notes: createNoteDocument(),
      },
  )
  const [book, setBook] = useState(base)
  const [error, setError] = useState<string | null>(null)
  const [noteError, setNoteError] = useState('')
  const [expandedEdge, setExpandedEdge] = useState<string | null>(null)
  const [expandedTactic, setExpandedTactic] = useState<string | null>(null)
  const write = useWritePlaybook()
  const labelsPending = useIsMutating({ mutationKey: [...TRADES_KEY, 'label-write'] }) > 0
  const saved = useRef(false)
  const nameInput = useRef<HTMLInputElement>(null)
  const motion = useEditorMotion()
  const saving = write.isPending || write.isSuccess
  const dirty = definitionKey(book) !== definitionKey(base)
  const stale = current && current.version !== base.version
  const discard = () => !dirty || window.confirm('Discard your unsaved playbook changes?')
  const close = () => {
    if (!saving && discard()) onClose()
  }
  useBlocker({
    shouldBlockFn: () => !saved.current && (write.isPending || !discard()),
    enableBeforeUnload: !write.isSuccess && (dirty || write.isPending),
  })
  const structure = book.structure ?? []
  const savedIds = new Set(base.structure?.flatMap((e) => [e.id, ...e.tactics.map((t) => t.id)]) ?? [])
  const ruleError = structureError(book)
  const problem = noteDocumentError(book.notes)
  function updateEdge(id: string, change: Partial<Edge>) {
    setBook((old) => ({
      ...old,
      structure: old.structure?.map((e) => (e.id === id ? { ...e, ...change } : e)),
    }))
  }
  function updateTactic(edgeId: string, id: string, change: Partial<Tactic>) {
    setBook((old) => ({
      ...old,
      structure: old.structure?.map((e) =>
        e.id === edgeId
          ? { ...e, tactics: e.tactics.map((t) => (t.id === id ? { ...t, ...change } : t)) }
          : e,
      ),
    }))
  }
  function blank(kind: LabelKind): Tactic {
    return {
      id: crypto.randomUUID(),
      label: { id: '', kind, name: '', color: null, archived: false },
      position: 0,
      archived: false,
      entryRules: [],
      exitRules: [],
    }
  }
  function addEdge() {
    const edge = { ...blank('EDGE'), tactics: [] }
    setBook((old) => ({ ...old, edges: [], entryTactics: [], structure: [...(old.structure ?? []), edge] }))
    setExpandedEdge(edge.id)
    motion.reveal(edge.id)
  }
  function addTactic(edge: Edge) {
    const tactic = blank('ENTRY_TACTIC')
    updateEdge(edge.id, { tactics: [...edge.tactics, tactic] })
    setExpandedTactic(tactic.id)
    motion.reveal(tactic.id)
  }
  function moveCard(edge: Edge, offset: number, tactic?: Tactic) {
    motion.anchor(document.getElementById('card-' + (tactic ?? edge).id))
    if (tactic) {
      const next = [...edge.tactics]
      const index = next.findIndex((t) => t.id === tactic.id)
      next.splice(index, 1)
      next.splice(index + offset, 0, tactic)
      updateEdge(edge.id, { tactics: next })
    } else {
      const next = [...structure]
      const index = next.findIndex((e) => e.id === edge.id)
      next.splice(index, 1)
      next.splice(index + offset, 0, edge)
      setBook((old) => ({ ...old, structure: next }))
    }
  }
  function moveRule(section: Section, source: string, target: string, rule: Rule) {
    if (source === target) return
    setBook((old) =>
      editRules(
        editRules(old, source, section, (rules) => rules.filter((r) => r.id !== rule.id)),
        target,
        section,
        (rules) => [...rules, rule],
      ),
    )
    const edge = structure.find((e) => e.id === target || e.tactics.some((t) => t.id === target))
    if (edge) {
      setExpandedEdge(edge.id)
      if (edge.id !== target) setExpandedTactic(target)
    }
    motion.reveal(rule.id, false, true)
  }
  const fields = (
    <fieldset inert={saving} className="min-w-0 space-y-6">
      {stale && (
        <div role="alert" className="flex flex-wrap items-center gap-3 text-sm">
          This playbook changed elsewhere.
          <Button
            variant="outline"
            onClick={() => {
              if (discard()) {
                setBase(current)
                setBook(current)
                setError(null)
                setNoteError('')
                write.reset()
              }
            }}
          >
            Load latest version
          </Button>
        </div>
      )}
      <div className="grid gap-2">
        <label htmlFor="playbook-name" className="text-sm font-medium">
          Name
        </label>
        <Input
          ref={nameInput}
          id="playbook-name"
          value={book.name}
          maxLength={100}
          placeholder="Volume setups"
          onChange={(event) => setBook({ ...book, name: event.target.value })}
        />
      </div>
      <section className="space-y-3">
        <div>
          <h3 className="font-medium">Playbook rules</h3>
          <p className="text-xs text-muted-foreground">
            Optional rules shared by every edge and entry tactic.
          </p>
        </div>
        {(['entryRules', 'exitRules'] as const).map((section) => (
          <RuleList
            key={section}
            title={'Playbook ' + (section === 'entryRules' ? 'Entry' : 'Exit')}
            rules={book[section]}
            shared
            change={(rules) => setBook((old) => ({ ...old, [section]: rules }))}
            targets={structure.map((e) => ({ id: e.id, name: e.label.name || 'Unnamed edge' }))}
            onMove={(rule, target) => moveRule(section, 'playbook', target, rule)}
            reveal={motion.reveal}
          />
        ))}
      </section>
      <section className="space-y-3">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <h3 className="font-medium">Edges</h3>
            <Tooltip>
              <TooltipTrigger
                type="button"
                aria-label="About edges and tactics"
                className="inline-flex size-6 items-center justify-center rounded-sm text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/40"
              >
                <Info className="size-3.5" aria-hidden />
              </TooltipTrigger>
              <TooltipContent side="top" className="max-w-72 text-sm">
                An edge describes the opportunity. Its entry tactics describe how you trade it. Select the
                tactics you used on each trade to build its checklist.
              </TooltipContent>
            </Tooltip>
          </div>
          <Button
            id="add-playbook-edge"
            type="button"
            variant="ghost"
            size="sm"
            disabled={structure.length >= 20}
            onClick={addEdge}
          >
            <Plus aria-hidden />
            Add edge
          </Button>
        </div>
        {!structure.length && (
          <p className="text-sm text-muted-foreground">
            Add an edge, then the entry tactics you use to trade it.
          </p>
        )}
        {structure.map((edge, edgeIndex) => (
          <SetupCard
            key={edge.id}
            value={edge}
            kind="EDGE"
            saved={savedIds.has(edge.id)}
            open={expandedEdge === edge.id}
            onOpenChange={(open) => {
              motion.anchor(document.getElementById('card-' + edge.id))
              setExpandedEdge(open ? edge.id : null)
            }}
            change={(change) => updateEdge(edge.id, change)}
            remove={() => {
              setBook((old) => ({ ...old, structure: old.structure?.filter((e) => e.id !== edge.id) }))
              motion.reveal('add-playbook-edge')
            }}
            up={edgeIndex ? () => moveCard(edge, -1) : undefined}
            down={edgeIndex < structure.length - 1 ? () => moveCard(edge, 1) : undefined}
            summary={
              edge.tactics.filter((t) => !t.archived).length +
              ' tactics · ' +
              (edge.entryRules.length + edge.exitRules.length) +
              ' shared rules'
            }
            onError={setError}
          >
            <p className="text-xs text-muted-foreground">
              These edge rules apply to every tactic you select below.
            </p>
            {(['entryRules', 'exitRules'] as const).map((section) => (
              <RuleList
                key={section}
                title={(edge.label.name || 'Edge') + ' ' + (section === 'entryRules' ? 'Entry' : 'Exit')}
                rules={edge[section]}
                shared
                inherited={book[section]}
                change={(rules) => updateEdge(edge.id, { [section]: rules })}
                targets={edge.tactics.map((t) => ({ id: t.id, name: t.label.name || 'Unnamed tactic' }))}
                promote={{ id: 'playbook', label: 'Share across playbook' }}
                onMove={(rule, target) => moveRule(section, edge.id, target, rule)}
                reveal={motion.reveal}
              />
            ))}
            <section className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <h4 className="text-sm font-medium">Entry tactics</h4>
                <Button
                  id={'add-tactic-' + edge.id}
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={edge.tactics.length >= 20}
                  onClick={() => addTactic(edge)}
                  aria-label={'Add entry tactic to ' + (edge.label.name || 'edge')}
                >
                  <Plus aria-hidden />
                  Add tactic
                </Button>
              </div>
              {!edge.tactics.length && (
                <p className="text-xs text-muted-foreground">
                  Add the different ways you enter this edge. Each tactic has its own rules.
                </p>
              )}
              {edge.tactics.map((tactic, tacticIndex) => (
                <SetupCard
                  key={tactic.id}
                  value={tactic}
                  kind="ENTRY_TACTIC"
                  saved={savedIds.has(tactic.id)}
                  open={expandedTactic === tactic.id}
                  onOpenChange={(open) => {
                    motion.anchor(document.getElementById('card-' + tactic.id))
                    setExpandedTactic(open ? tactic.id : null)
                  }}
                  change={(change) => updateTactic(edge.id, tactic.id, change)}
                  remove={() => {
                    updateEdge(edge.id, { tactics: edge.tactics.filter((t) => t.id !== tactic.id) })
                    motion.reveal('add-tactic-' + edge.id)
                  }}
                  up={tacticIndex ? () => moveCard(edge, -1, tactic) : undefined}
                  down={tacticIndex < edge.tactics.length - 1 ? () => moveCard(edge, 1, tactic) : undefined}
                  summary={tactic.entryRules.length + ' entry · ' + tactic.exitRules.length + ' exit rules'}
                  onError={setError}
                >
                  {(['entryRules', 'exitRules'] as const).map((section) => (
                    <RuleList
                      key={section}
                      title={
                        (tactic.label.name || 'Tactic') + ' ' + (section === 'entryRules' ? 'Entry' : 'Exit')
                      }
                      rules={tactic[section]}
                      inherited={[...book[section], ...edge[section]]}
                      change={(rules) => updateTactic(edge.id, tactic.id, { [section]: rules })}
                      targets={[{ id: edge.id, name: edge.label.name || 'This edge' }]}
                      shareTarget={edge.id}
                      onMove={(rule, target) => moveRule(section, tactic.id, target, rule)}
                      reveal={motion.reveal}
                    />
                  ))}
                </SetupCard>
              ))}
            </section>
          </SetupCard>
        ))}
      </section>
      {ruleError && <p className="text-sm text-muted-foreground">{ruleError}</p>}
      <section className="space-y-2">
        <h3 className="text-sm font-medium">Notes</h3>
        <div className="rounded-xl border p-3">
          <PlaybookNotes
            key={base.version}
            initialValue={base.notes}
            disabled={false}
            onError={setNoteError}
            onChange={(notes) => setBook((old) => ({ ...old, notes }))}
          />
        </div>
        {(noteError || problem) && (
          <p role="alert" className="text-sm text-destructive">
            {noteError || problem}
          </p>
        )}
      </section>
      {(error || write.error) && (
        <p role="alert" className="text-sm text-destructive">
          {error || tradeErrorMessage(write.error, 'Could not confirm the save. Retry with the same draft.')}
        </p>
      )}
    </fieldset>
  )
  return (
    <Dialog
      open={!write.isSuccess}
      onOpenChange={(open) => {
        if (!open) close()
      }}
      onOpenChangeComplete={(open) => {
        if (!open && write.isSuccess) onSaved(write.data)
      }}
    >
      <DialogContent
        initialFocus={nameInput}
        overlayClassName="data-closed:duration-150 data-closed:ease-out motion-reduce:data-closed:animate-none"
        className="flex max-h-[calc(100dvh-2rem)] flex-col gap-0 overflow-hidden rounded-2xl p-0 font-sans sm:max-w-2xl data-closed:zoom-out-98 data-closed:duration-150 data-closed:ease-out motion-reduce:data-closed:animate-none"
      >
        <DialogHeader className="shrink-0 gap-1 border-b px-5 py-4 pr-12 sm:pl-6">
          <DialogTitle className="font-[inherit] text-xl font-semibold tracking-tight">
            {current ? 'Edit playbook' : 'New playbook'}
          </DialogTitle>
          <DialogDescription>
            Shared across your workspaces.{current && ' Changes apply to future reviews.'}
          </DialogDescription>
        </DialogHeader>
        <ScrollArea
          viewportRef={motion.viewport}
          onWheelCapture={motion.cancel}
          onPointerDownCapture={motion.cancel}
          onKeyDownCapture={motion.cancel}
          className="flex min-h-0 flex-col overflow-hidden [&>[data-slot=scroll-area-viewport]]:overscroll-contain [&>[data-slot=scroll-area-viewport]]:[overflow-anchor:none]"
        >
          <div className="px-5 py-5 sm:px-6">{fields}</div>
        </ScrollArea>
        <DialogFooter className="m-0 shrink-0 flex-row justify-end gap-2 px-5 py-3 sm:px-6">
          <Button variant="outline" disabled={saving} onClick={close}>
            Cancel
          </Button>
          <Button
            disabled={
              !!(
                saving ||
                labelsPending ||
                stale ||
                !book.name.trim() ||
                problem ||
                ruleError ||
                noteError ||
                !dirty
              )
            }
            onClick={() => {
              setError(null)
              write.mutate(
                { book },
                {
                  onSuccess: () => {
                    saved.current = true
                  },
                },
              )
            }}
          >
            {saving ? 'Saving…' : 'Save playbook'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
