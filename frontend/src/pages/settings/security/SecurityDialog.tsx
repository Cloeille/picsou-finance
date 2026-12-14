import { Fragment, useState, type ReactNode } from 'react'
import { Dialog, DialogContent } from '@/components/ui/dialog'

export type RecoveryCodeControls = {
  locked: boolean
  setLocked: (locked: boolean) => void
}

type SecurityDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  className: string
  children: ReactNode | ((controls: RecoveryCodeControls) => ReactNode)
}

export function SecurityDialog({ open, onOpenChange, className, children }: SecurityDialogProps) {
  // Radix owns the exit animation and unmounts the form when it ends. A reopen
  // can interrupt that animation, so give each opening a fresh form even then.
  const [session, setSession] = useState({ open, key: 0, locked: false })
  if (open !== session.open) {
    setSession(open ? { open, key: session.key + 1, locked: false } : { ...session, open })
  }

  // The server replaces the previous codes before returning their only readable copy.
  // Keep the form mounted until acknowledgement or failure. A late failure from
  // an earlier opening must never unlock the current one.
  const setLocked = (locked: boolean) => {
    setSession(current => current.open && current.key === session.key ? { ...current, locked } : current)
  }
  const handleOpenChange = (next: boolean) => {
    if (next || !session.locked) onOpenChange(next)
  }

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className={className} showCloseButton={!session.locked}>
        <Fragment key={session.key}>
          {typeof children === 'function' ? children({ locked: session.locked, setLocked }) : children}
        </Fragment>
      </DialogContent>
    </Dialog>
  )
}
