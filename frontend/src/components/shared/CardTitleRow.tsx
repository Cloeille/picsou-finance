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
 * link. When the two do not fit on one line (a phone, a long title beside a period choice), the
 * action drops under the title, still at the end, rather than break the title over two lines.
 */
export function CardTitleRow({ title, info, action, isActionGhost = true }: {
  title: string
  /** Accessible name and content of the explanation beside the title. */
  info?: { label: string; content: string }
  action?: ReactNode
  /**
   * Whether the action is a ghost button, whose padding is pulled into the card's margin. A
   * control with its own edge (a period choice) is left where it is, on the content edge.
   */
  isActionGhost?: boolean
}) {
  return (
    <div className="mb-3 flex min-h-8 flex-wrap items-center justify-between gap-x-3 gap-y-2">
      <div className="flex min-w-0 items-center gap-1.5">
        <Heading level={2}>{title}</Heading>
        {info && <InfoTip label={info.label} content={info.content} />}
      </div>
      {/* A ghost button keeps 12 px of padding around its label; pulling it out by as much
          lands its caret on the content edge, where the amounts and chevrons below end. */}
      {action && <span className={isActionGhost ? 'ms-auto -me-3 shrink-0' : 'ms-auto flex shrink-0'}>{action}</span>}
    </div>
  )
}
