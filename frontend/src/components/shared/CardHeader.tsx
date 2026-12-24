import type { ReactNode } from 'react'
import { Heading } from '@astryxdesign/core/Heading'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { Text } from '@astryxdesign/core/Text'

/**
 * A card's title row: the heading, and the card's own actions at its end, with an optional
 * line under them. On a phone the actions drop under the heading, still at the end, rather than
 * break it over two lines. A card that holds nothing else ends on it without a gap of its own.
 *
 * `help` explains what the card is about, behind an info icon beside the title: an explanation
 * read once should not stay on screen as a line under every title. `hint` stays for a line that
 * says something about the member's own data (how many rules, the next sync), read each visit.
 */
export function CardHeader({
  title,
  hint,
  help,
  actions,
}: {
  title: string
  hint?: ReactNode
  help?: string
  actions?: ReactNode
}) {
  return (
    <div className="mb-3 flex flex-col gap-1 last:mb-0">
      <div className="flex min-h-8 flex-wrap items-center justify-between gap-x-3 gap-y-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <Heading level={2}>{title}</Heading>
          {help && <InfoTip label={title} content={help} />}
        </div>
        {actions && <div className="ml-auto flex shrink-0 items-center gap-2">{actions}</div>}
      </div>
      {hint && <Text type="supporting" color="secondary">{hint}</Text>}
    </div>
  )
}
