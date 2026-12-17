import type { ReactNode } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { InfoTip } from '@astryxdesign/core/InfoTip'

/** The "see more" link of a card: ghost and small, with a full touch target. */
export function CardLink({ label, href }: { label: string; href: string }) {
  return (
    <Button label={label} variant="ghost" size="sm" endContent={<Icon icon="chevronRight" />} href={href} className="picsou-touch-hit" />
  )
}

/**
 * Title row of a card on the home page or the Budget's month, with an optional explanation and
 * link.
 */
export function CardTitleRow({ title, info, action }: {
  title: string
  /** Accessible name and content of the explanation beside the title. */
  info?: { label: string; content: string }
  action?: ReactNode
}) {
  return (
    <div className="mb-3 flex min-h-8 items-center justify-between gap-3">
      <div className="flex min-w-0 items-center gap-1.5">
        <Heading level={2}>{title}</Heading>
        {info && <InfoTip label={info.label} content={info.content} />}
      </div>
      {/* A ghost button keeps 12 px of padding around its label; pulling it out by as much
          lands its caret on the content edge, where the amounts and chevrons below end. */}
      {action && <span className="-me-3 shrink-0">{action}</span>}
    </div>
  )
}
