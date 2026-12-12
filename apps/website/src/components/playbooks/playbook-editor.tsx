import { useQueryClient } from '@tanstack/react-query'
import { useBlocker } from '@tanstack/react-router'
import { ArrowDown, ArrowUp, BookOpen, ChevronDown, Plus, X } from 'lucide-react'
import { useRef, useState } from 'react'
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
import { Input } from '@/components/ui/input'
import { ScrollArea } from '@/components/ui/scroll-area'
import type { JournalLabel } from '@/lib/client/trades/labels'
import { TRADES_KEY } from '@/lib/client/trades/trades'
import { createNoteDocument, noteDocumentError, noteText } from '@/lib/client/trades/note-document'
import { definitionKey, type Playbook, type Rule, useWritePlaybook } from '@/lib/client/trades/playbooks'
import { tradeErrorMessage } from '@/lib/client/trades/trades-model'

function RuleList({ title, rules, change }: { title: string; rules: Rule[]; change: (rules: Rule[]) => void }) {
  function move(index: number, offset: number) {
    const next = [...rules]
    const [rule] = next.splice(index, 1)
    next.splice(index + offset, 0, rule)
    change(next)
    requestAnimationFrame(() => document.getElementById(rule.id)?.focus())
  }

  return (
    <section className="space-y-2">
      <h3 className="text-sm font-medium">{title} rules</h3>
      {rules.map((rule, i) => (
        <div className="flex items-center gap-1" key={rule.id}>
          <span className="w-5 text-xs tabular-nums text-muted-foreground">{i + 1}.</span>
          <Input
            id={rule.id}
            aria-label={`${title} rule ${i + 1}`}
            required
            maxLength={500}
            value={rule.text}
            placeholder={
              title === 'Entry' ? 'Wait for a candle close above the range' : 'Exit on a break below support'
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
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label={`Remove ${title} rule ${i + 1}`}
            onClick={() => change(rules.filter((r) => r !== rule))}
          >
            <X />
          </Button>
        </div>
      ))}
      <Button
        variant="outline"
        size="sm"
        type="button"
        disabled={rules.length >= 50}
        onClick={() => {
          const id = crypto.randomUUID()
          change([...rules, { id, text: '' }])
          requestAnimationFrame(() => document.getElementById(id)?.focus())
        }}
      >
        <Plus />
        Add {title.toLowerCase()} rule
      </Button>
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
  const client = useQueryClient()
  const saved = useRef(false)
  const nameInput = useRef<HTMLInputElement>(null)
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

  const rules = [...book.entryRules, ...book.exitRules]
  const ruleError = !rules.length
    ? 'Add at least one entry or exit rule.'
    : rules.some((r) => !r.text.trim())
      ? 'Fill in or remove blank rules.'
      : ''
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
      <div className="grid gap-4 sm:grid-cols-2">
        {(['edges', 'entryTactics'] as const).map((field) => (
          <div key={field} className="min-w-0 space-y-2">
            <label htmlFor={field} className="text-sm font-medium">
              {field === 'edges' ? 'Edges' : 'Entry tactics'}
            </label>
            <LabelMultiSelect
              id={field}
              kind={field === 'edges' ? 'EDGE' : 'ENTRY_TACTIC'}
              placeholder="Find or create…"
              chosen={book[field]}
              value={book[field].map((l) => l.id)}
              onError={setError}
              onChange={(ids) => {
                const labels = client.getQueryData<{ journalLabels: JournalLabel[] }>([
                  ...TRADES_KEY,
                  'labels',
                ])?.journalLabels
                const selected = ids.map(
                  (id) => labels?.find((l) => l.id === id) ?? book[field].find((l) => l.id === id),
                )
                if (selected.some((l) => !l)) {
                  setError('Could not refresh labels. Try selecting the label again.')
                  return
                }
                setBook((previous) => ({ ...previous, [field]: selected }))
              }}
            />
          </div>
        ))}
      </div>
      <RuleList title="Entry" rules={book.entryRules} change={(entryRules) => setBook({ ...book, entryRules })} />
      <RuleList title="Exit" rules={book.exitRules} change={(exitRules) => setBook({ ...book, exitRules })} />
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
          setError(null)
          write.mutate(
            { book },
            {
              onSuccess: (value) => {
                saved.current = true
                if (current) onSaved(value)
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

  if (!current) {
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
            <DialogTitle className="font-[inherit] text-xl font-semibold tracking-tight">New playbook</DialogTitle>
            <DialogDescription>Shared across your workspaces.</DialogDescription>
          </DialogHeader>
          <ScrollArea className="flex min-h-0 flex-col overflow-hidden [&>[data-slot=scroll-area-viewport]]:overscroll-contain">
            <div className="px-5 py-5 sm:px-6">{fields}</div>
          </ScrollArea>
          <DialogFooter className="m-0 shrink-0 flex-row justify-end gap-2 px-5 py-3 sm:px-6">{actions}</DialogFooter>
        </DialogContent>
      </Dialog>
    )
  }

  return (
    <div className="mx-auto max-w-3xl space-y-6">
      <div className="space-y-1">
        <h1 className="text-2xl font-semibold tracking-tight">Edit playbook</h1>
        <p className="text-sm text-muted-foreground">Shared across your workspaces. Changes apply to future reviews.</p>
      </div>
      {fields}
      <div className="sticky bottom-0 z-10 flex justify-end gap-2 border-t bg-white py-3 dark:bg-neutral-900">
        {actions}
      </div>
    </div>
  )
}
