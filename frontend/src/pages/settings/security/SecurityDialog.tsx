import { Fragment, useState, type ReactNode } from 'react'
import { Dialog, DialogContent } from '@/components/ui/dialog'

type SecurityDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  className: string
  children: ReactNode
}

export function SecurityDialog({ open, onOpenChange, className, children }: SecurityDialogProps) {
  // Radix owns the exit animation and unmounts the form when it ends. A reopen
  // can interrupt that animation, so give each opening a fresh form even then.
  const [session, setSession] = useState({ open, key: 0 })
  if (open !== session.open) {
    setSession({ open, key: open ? session.key + 1 : session.key })
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className={className}>
        <Fragment key={session.key}>{children}</Fragment>
      </DialogContent>
    </Dialog>
  )
}
