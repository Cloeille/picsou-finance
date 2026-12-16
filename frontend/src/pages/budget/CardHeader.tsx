import type { ReactNode } from 'react'
import { Heading } from '@astryxdesign/core/Heading'
import { Text } from '@astryxdesign/core/Text'

/**
 * A Budget card's title row: the heading, and the card's own actions at its end, with an optional
 * line under them. On a phone the actions drop under the heading, still at the end, rather than
 * break it over two lines.
 */
export function CardHeader({ title, hint, actions }: { title: string; hint?: ReactNode; actions?: ReactNode }) {
  return (
    <div className="mb-3 flex flex-col gap-1">
      <div className="flex min-h-8 flex-wrap items-center justify-between gap-x-3 gap-y-2">
        <Heading level={2}>{title}</Heading>
        {actions && <div className="ml-auto flex shrink-0 items-center gap-2">{actions}</div>}
      </div>
      {hint && <Text type="supporting" color="secondary">{hint}</Text>}
    </div>
  )
}
