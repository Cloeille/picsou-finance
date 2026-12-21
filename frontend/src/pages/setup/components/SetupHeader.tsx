import type { ReactNode } from 'react'

/**
 * The top of a setup step: what the step is for, in a title and one or two sentences under it.
 * Every step opens the same way, so the eye knows where to look after Continue.
 */
export function SetupHeader({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <header className="flex flex-col items-center gap-3 text-center">
      {/* Focusable from code only: a flow that changes step in place (Enable Banking) moves the
          focus here, since the button that moved on is gone. */}
      <h1 tabIndex={-1} className="text-3xl font-semibold tracking-tight text-balance sm:text-4xl">{title}</h1>
      {children && <p className="max-w-lg text-base text-pretty text-muted-foreground">{children}</p>}
    </header>
  )
}
