import { Fragment, useState, type ReactNode } from 'react'
import { Dialog } from '@astryxdesign/core/Dialog'

export type RecoveryCodeControls = {
  locked: boolean
  setLocked: (locked: boolean) => void
}

type SecurityDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  children: ReactNode | ((controls: RecoveryCodeControls) => ReactNode)
}

/**
 * The dialog every security step opens in. Its content is mounted only while it is open, so a
 * password typed before a close is gone at the next opening.
 */
export function SecurityDialog({ open, onOpenChange, children }: SecurityDialogProps) {
  // A key per opening: a reopen gets a fresh form even if the previous one was still unmounting.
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
    // `required` while locked: neither Escape nor a click beside the dialog closes it then.
    <Dialog
      isOpen={open}
      onOpenChange={handleOpenChange}
      width={480}
      padding={6}
      purpose={session.locked ? 'required' : 'form'}
    >
      {open && (
        <Fragment key={session.key}>
          {typeof children === 'function' ? children({ locked: session.locked, setLocked }) : children}
        </Fragment>
      )}
    </Dialog>
  )
}
