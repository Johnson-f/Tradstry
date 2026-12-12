import { Layers2, Tag } from 'lucide-react'
import { useRef } from 'react'
import { JournalLabelsSettings } from '@/components/trades/labels-settings'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog'

export function ManageLabelsDialog({ triggerStyle = 'button' }: { triggerStyle?: 'button' | 'link' }) {
  const search = useRef<HTMLInputElement>(null)

  return (
    <Dialog>
      <DialogTrigger
        title="Manage Labels"
        render={
          triggerStyle === 'link' ? (
            <button
              type="button"
              className="cursor-pointer rounded-sm text-foreground underline underline-offset-4 outline-offset-4 focus-visible:outline-2 focus-visible:outline-ring"
            />
          ) : (
            <Button variant="outline" size="sm" className="h-8 gap-1.5 px-3 max-sm:w-8 max-sm:px-0" />
          )
        }
      >
        {triggerStyle === 'link' ? (
          'Manage labels'
        ) : (
          <>
            <Tag className="size-3.5" strokeWidth={1.5} aria-hidden />
            <span className="max-sm:sr-only">Manage Labels</span>
          </>
        )}
      </DialogTrigger>
      <DialogContent
        initialFocus={search}
        className="top-(--labels-top) flex max-h-[calc(100dvh-var(--labels-top)-1rem)] translate-y-0 flex-col gap-0 overflow-hidden rounded-2xl p-0 font-sans shadow-xl [--labels-top:max(1rem,calc(50dvh-18rem))] sm:max-w-[38rem] motion-reduce:animate-none [&>[data-slot=dialog-close]]:top-4 [&>[data-slot=dialog-close]]:right-4"
      >
        <DialogHeader className="shrink-0 px-5 pt-4 pr-12 sm:pl-6">
          <DialogTitle className="font-[inherit] text-xl leading-7 font-semibold tracking-tight outline-none">
            Manage Labels
          </DialogTitle>
          <DialogDescription className="sr-only">
            Search all labels, choose a category to add a label, or select a name to rename it.
          </DialogDescription>
        </DialogHeader>
        <JournalLabelsSettings searchRef={search} />
        <DialogFooter className="m-0 shrink-0 flex-row items-center justify-between gap-3 bg-background px-5 py-3 sm:justify-between sm:px-6">
          <p className="flex items-center gap-2 text-xs text-muted-foreground">
            <Layers2 className="size-3.5 shrink-0" aria-hidden />
            Shared across workspaces
          </p>
          <DialogClose render={<Button className="h-8 px-5" />}>Done</DialogClose>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
