import { useQueryClient } from '@tanstack/react-query'
import { useBlocker } from '@tanstack/react-router'
import { Archive, ArchiveRestore, ArrowDown, ArrowUp, BookOpen, ChevronDown, Ellipsis, Info, Plus, Trash2 } from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'
import { LabelMultiSelect } from '@/components/trades/label-picker'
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
import type { JournalLabel } from '@/lib/client/trades/labels'
import { TRADES_KEY } from '@/lib/client/trades/trades'
import { createNoteDocument, noteDocumentError, noteText } from '@/lib/client/trades/note-document'
import {
  definitionKey,
  type Playbook,
  type Rule,
  type Variation,
  useWritePlaybook,
} from '@/lib/client/trades/playbooks'
import { tradeErrorMessage } from '@/lib/client/trades/trades-model'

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
            input.animate?.(
              [{ backgroundColor: 'var(--accent)' }, { backgroundColor: 'transparent' }],
              { duration: 800, easing: 'ease-out' },
            ) ?? null
          void highlight.current?.finished.catch(() => {})
        }
        focused = true
      }
      const bounds = viewport.current.getBoundingClientRect()
      const rect = input.getBoundingClientRect()
      if (rect.top < bounds.top + 12) viewport.current.scrollTop += rect.top - bounds.top - 12
      else if (rect.bottom > bounds.bottom - 12) viewport.current.scrollTop += rect.bottom - bounds.bottom + 12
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
  onMove,
  reveal,
}: {
  title: string
  rules: Rule[]
  change: (rules: Rule[]) => void
  targets?: Array<{ id: string; name: string }>
  shared?: boolean
  inherited?: Rule[]
  onMove?: (rule: Rule, target: string) => void
  reveal: (id: string) => void
}) {
  const label = shared ? title : title.endsWith('Entry') ? 'Entry' : 'Exit'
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
        <h3 className="text-sm font-medium">{label} rules</h3>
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
            <ChevronDown className="size-3.5 shrink-0 transition-transform duration-180 group-data-panel-open:rotate-180 motion-reduce:transition-none" aria-hidden />
            {inherited.length} shared {label.toLowerCase()} {inherited.length === 1 ? 'rule applies' : 'rules apply'}
          </CollapsibleTrigger>
          <CollapsibleContent className="h-(--collapsible-panel-height) overflow-hidden transition-[height] duration-180 ease-out data-starting-style:h-0 data-ending-style:h-0 motion-reduce:transition-none">
            <ol className="list-decimal space-y-1 py-2 pl-6 text-xs leading-relaxed text-muted-foreground">
              {inherited.map((rule) => (
                <li key={rule.id} className="break-words">{rule.text || 'Untitled rule'}</li>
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
                title.endsWith('Entry') ? 'Wait for a candle close above the range' : 'Exit on a break below support'
              }
              onChange={(event) => change(rules.map((r) => (r === rule ? { ...r, text: event.target.value } : r)))}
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
                      if (checked) onMove(rule, 'shared')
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
                  finalFocus={() => document.getElementById(movedRule.current === rule.id ? rule.id : `shared-${rule.id}`)}
                >
                  <PopoverTitle className="text-xs">Choose a variation to turn off sharing</PopoverTitle>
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
                        {target.name || 'Unnamed variation'}
                      </Button>
                    ))}
                  </div>
                  <Button type="button" variant="outline" size="sm" onClick={() => setChoosingFor(null)}>
                    Keep shared
                  </Button>
                </PopoverContent>
              </Popover>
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

function LabelFields({
  value,
  change,
  onError,
  prefix,
}: {
  value: Pick<Variation, 'edges' | 'entryTactics'>
  change: (next: Partial<Pick<Variation, 'edges' | 'entryTactics'>>) => void
  onError: (message: string | null) => void
  prefix: string
}) {
  const client = useQueryClient()
  const id = useId()
  return (
    <div className="grid gap-4 sm:grid-cols-2">
      {(['edges', 'entryTactics'] as const).map((field) => (
        <div key={field} className="min-w-0 space-y-2">
          <label htmlFor={id + field} className="text-sm font-medium">
            {field === 'edges' ? 'Edges' : 'Entry tactics'}
          </label>
          <LabelMultiSelect
            id={id + field}
            aria-label={`${prefix} ${field === 'edges' ? 'edges' : 'entry tactics'}`}
            kind={field === 'edges' ? 'EDGE' : 'ENTRY_TACTIC'}
            placeholder="Find or create…"
            chosen={value[field]}
            value={value[field].map((l) => l.id)}
            onError={onError}
            onChange={(ids) => {
              const labels = client.getQueryData<{ journalLabels: JournalLabel[] }>([
                ...TRADES_KEY,
                'labels',
              ])?.journalLabels
              const next = ids.map((key) => labels?.find((l) => l.id === key) ?? value[field].find((l) => l.id === key))
              if (next.some((l) => !l)) {
                onError('Could not refresh labels. Try selecting the label again.')
                return
              }
              change({ [field]: next })
            }}
          />
        </div>
      ))}
    </div>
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
          <div className="mx-4 border-t border-border/70 [&_[role=textbox]]:py-3 [&_[role=textbox]>:last-child]:mb-0">
            {notes}
          </div>
        </CollapsibleContent>
      </Collapsible>
    )
  }

  return (
    <div className="min-w-0">
      <h3 className="font-medium text-sm">Playbook notes</h3>
      {notes}
    </div>
  )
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
        entryRules: [],
        exitRules: [],
        edges: [],
        entryTactics: [],
        notes: createNoteDocument(),
      },
  )
  const [book, setBook] = useState(base)
  const [error, setError] = useState<string | null>(null)
  const [noteError, setNoteError] = useState('')
  const write = useWritePlaybook()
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

  const variations = book.variations ?? []
  const [expanded, setExpanded] = useState<string | null>(null)
  const rules = [...book.entryRules, ...book.exitRules, ...variations.flatMap((v) => [...v.entryRules, ...v.exitRules])]
  const active = variations.filter((v) => !v.archived)
  const sharedCount = book.entryRules.length + book.exitRules.length
  const ruleError = rules.some((r) => !r.text.trim())
    ? 'Fill in or remove blank rules.'
    : !variations.length && !sharedCount
      ? 'Add at least one entry or exit rule.'
      : active.some((v) => sharedCount + v.entryRules.length + v.exitRules.length === 0)
        ? 'Each active variation needs at least one shared or variation rule.'
        : active.some(
              (v) =>
                book.entryRules.length + v.entryRules.length > 50 || book.exitRules.length + v.exitRules.length > 50,
            )
          ? 'Each effective section can have at most 50 rules.'
          : variations.some((v) => !v.name.trim())
            ? 'Name each variation.'
            : ''
  function updateVariation(id: string, change: Partial<Variation>) {
    setBook((previous) => ({
      ...previous,
      variations: previous.variations?.map((v) => (v.id === id ? { ...v, ...change } : v)),
    }))
  }
  function addVariation() {
    const id = crypto.randomUUID()
    setBook((previous) => ({
      ...previous,
      edges: [],
      entryTactics: [],
      variations: [
        ...(previous.variations ?? []),
        {
          id,
          create: true,
          name: previous.variations?.length ? 'New variation' : 'Original setup',
          position: previous.variations?.length ?? 0,
          archived: false,
          edges: previous.variations?.length ? [] : previous.edges,
          entryTactics: previous.variations?.length ? [] : previous.entryTactics,
          entryRules: [],
          exitRules: [],
        },
      ],
    }))
    setExpanded(id)
    motion.reveal(id, true)
  }
  function moveRule(section: 'entryRules' | 'exitRules', source: string, target: string, rule: Rule) {
    if (!target || target === source) return
    setBook((previous) => ({
      ...previous,
      [section]:
        source === 'shared'
          ? previous[section].filter((r) => r.id !== rule.id)
          : target === 'shared'
            ? [...previous[section], rule]
            : previous[section],
      variations: previous.variations?.map((v) => ({
        ...v,
        [section]:
          v.id === source
            ? v[section].filter((r) => r.id !== rule.id)
            : v.id === target
              ? [...v[section], rule]
              : v[section],
      })),
    }))
    if (target !== 'shared') setExpanded(target)
    motion.reveal(rule.id, false, true)
  }
  const problem = noteDocumentError(book.notes)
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
      <div className="space-y-2">
        <label htmlFor="playbook-name" className="text-sm font-medium">
          Name
        </label>
        <Input
          ref={nameInput}
          id="playbook-name"
          value={book.name}
          maxLength={100}
          placeholder="Opening Range Breakout"
          onChange={(event) => setBook({ ...book, name: event.target.value })}
        />
      </div>
      {!variations.length && (
        <LabelFields
          value={book}
          prefix="Playbook"
          onError={setError}
          change={(change) => setBook((previous) => ({ ...previous, ...change }))}
        />
      )}
      {variations.length > 0 && (
        <p className="text-sm text-muted-foreground">
          Shared rules apply to every variation. Each trade uses one variation.
        </p>
      )}
      {(['entryRules', 'exitRules'] as const).map((section) => (
        <RuleList
          key={section}
          title={`${variations.length ? 'Shared ' : ''}${section === 'entryRules' ? 'Entry' : 'Exit'}`}
          rules={book[section]}
          change={(rules) => setBook((previous) => ({ ...previous, [section]: rules }))}
          targets={variations.map((v) => ({ id: v.id, name: v.name }))}
          shared={variations.length > 0}
          onMove={(rule, target) => moveRule(section, 'shared', target, rule)}
          reveal={motion.reveal}
        />
      ))}
      <section className="space-y-3">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <h3 className="font-medium">Variations</h3>
            <Tooltip>
              <TooltipTrigger
                type="button"
                aria-label="About variations"
                className="inline-flex size-6 items-center justify-center rounded-sm text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/40"
              >
                <Info className="size-3.5" aria-hidden />
              </TooltipTrigger>
              <TooltipContent side="top" sideOffset={6} className="max-w-72 text-sm leading-relaxed">
                A variation is a saved setup inside a playbook, such as Breakout or Pullback. Each has its own edges,
                entry tactics and rules. Choose one when journaling a trade to load its setup plus any shared rules.
              </TooltipContent>
            </Tooltip>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="text-muted-foreground hover:text-foreground"
            onClick={addVariation}
            disabled={variations.length >= 20}
          >
            <Plus aria-hidden />
            Add variation
          </Button>
        </div>
        {!variations.length && <p className="text-sm text-muted-foreground">Different ways to trade this playbook.</p>}
        {variations.map((v, i) => (
          <Collapsible
            key={v.id}
            open={expanded === v.id}
            onOpenChange={(open) => {
              motion.anchor(document.getElementById(`variation-header-${v.id}`))
              setExpanded(open ? v.id : null)
            }}
            className="overflow-hidden rounded-xl border border-border/70 transition-colors duration-180 data-open:border-border motion-reduce:transition-none"
          >
            <div
              id={`variation-header-${v.id}`}
              className={`flex min-h-14 items-center gap-1 px-2 py-2 ${expanded === v.id ? 'bg-muted/40' : ''}`}
            >
              <CollapsibleTrigger
                type="button"
                aria-label={`${expanded === v.id ? 'Collapse' : 'Expand'} ${v.name || 'variation'}`}
                className={`group flex min-w-0 items-center gap-2 rounded-md text-left outline-none hover:bg-muted/40 focus-visible:ring-2 focus-visible:ring-ring/40 ${expanded === v.id ? 'size-8 shrink-0 justify-center' : 'flex-1 p-1.5'}`}
              >
                <ChevronDown className="size-4 shrink-0 text-muted-foreground transition-transform duration-180 group-data-panel-open:rotate-180 motion-reduce:transition-none" aria-hidden />
                {expanded !== v.id && (
                  <span className="min-w-0 flex-1">
                    <span className="block break-words text-sm font-medium">{v.name || 'Unnamed variation'}</span>
                    <span className="block text-xs text-muted-foreground">
                      {v.entryRules.length + book.entryRules.length} entry · {v.exitRules.length + book.exitRules.length} exit rules
                      {sharedCount > 0 && ' · Includes shared'}
                    </span>
                  </span>
                )}
              </CollapsibleTrigger>
              {expanded === v.id && (
                <Input
                  id={v.id}
                  aria-label="Variation name"
                  className="h-9 flex-1 border-transparent bg-transparent px-2 font-medium hover:border-input focus-visible:bg-background dark:bg-transparent"
                  value={v.name}
                  maxLength={100}
                  placeholder="Variation name"
                  onChange={(event) => updateVariation(v.id, { name: event.target.value })}
                />
              )}
              {v.archived && <span className="px-1 text-xs text-muted-foreground">Archived</span>}
              <DropdownMenu>
                <DropdownMenuTrigger
                  render={<Button variant="ghost" size="icon-sm" />}
                  aria-label={`Actions for ${v.name || 'variation'}`}
                  className="shrink-0 text-muted-foreground"
                >
                  <Ellipsis aria-hidden />
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="w-40 motion-reduce:animate-none">
                  {[-1, 1].filter((offset) => i + offset >= 0 && i + offset < variations.length).map((offset) => (
                    <DropdownMenuItem
                      key={offset}
                      onClick={() => {
                        const next = [...variations]
                        next.splice(i, 1)
                        next.splice(i + offset, 0, v)
                        motion.anchor(document.getElementById(`variation-header-${v.id}`))
                        setBook((previous) => ({ ...previous, variations: next }))
                      }}
                    >
                      {offset < 0 ? <ArrowUp /> : <ArrowDown />}
                      Move {offset < 0 ? 'up' : 'down'}
                    </DropdownMenuItem>
                  ))}
                  <DropdownMenuItem onClick={() => updateVariation(v.id, { archived: !v.archived })}>
                    {v.archived ? <ArchiveRestore /> : <Archive />}
                    {v.archived ? 'Restore' : 'Archive'}
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
            <CollapsibleContent className="h-(--collapsible-panel-height) overflow-hidden transition-[height] duration-180 ease-[cubic-bezier(0.23,1,0.32,1)] data-starting-style:h-0 data-ending-style:h-0 motion-reduce:transition-none">
              <div className="space-y-3.5 border-t border-border/60 p-3 sm:p-3.5">
                <LabelFields
                  value={v}
                  prefix={v.name}
                  onError={setError}
                  change={(change) => updateVariation(v.id, change)}
                />
                {(['entryRules', 'exitRules'] as const).map((section) => (
                  <RuleList
                    key={section}
                    title={`${v.name} ${section === 'entryRules' ? 'Entry' : 'Exit'}`}
                    rules={v[section]}
                    inherited={book[section]}
                    change={(rules) => updateVariation(v.id, { [section]: rules })}
                    targets={[{ id: 'shared', name: 'Shared rules' }]}
                    onMove={(rule, target) => moveRule(section, v.id, target, rule)}
                    reveal={motion.reveal}
                  />
                ))}
              </div>
            </CollapsibleContent>
          </Collapsible>
        ))}
        {variations.length > 0 && !active.length && (
          <p className="text-sm text-muted-foreground">
            Restore or add a variation before applying this playbook to a new trade.
          </p>
        )}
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
            onChange={(notes) => {
              setBook((previous) => ({ ...previous, notes }))
              setNoteError('')
            }}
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
  const actions = (
    <>
      <Button variant="outline" disabled={saving} onClick={close}>
        Cancel
      </Button>
      <Button
        className="relative"
        disabled={!!(saving || stale || !book.name.trim() || problem || ruleError || noteError || !dirty)}
        onClick={() => {
          if (
            base.version &&
            !base.variations?.length &&
            variations.length &&
            !window.confirm(
              'Future trades will require a variation. Existing reviews stay unchanged. Save this conversion?',
            )
          )
            return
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
        <span className={saving ? 'invisible' : undefined}>Save playbook</span>
        {saving && <span className="absolute">Saving…</span>}
      </Button>
    </>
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
        <DialogFooter className="m-0 shrink-0 flex-row justify-end gap-2 px-5 py-3 sm:px-6">{actions}</DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
