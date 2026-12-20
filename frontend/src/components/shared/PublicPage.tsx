import type { ReactNode } from 'react'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { LinkProvider } from '@astryxdesign/core/Link'
import { Text } from '@astryxdesign/core/Text'
import { RouterLink } from '@/components/layout/RouterLink'
import { PicsouWordmark } from './PicsouWordmark'

/**
 * The frame of the pages a visitor sees outside the app: signing in and its second step, activating
 * an account, authorising an application, waiting for the server. The wordmark says where they
 * are and one card holds the task. The column hangs from a fixed height rather than sitting in the
 * middle of the window: a message that appears in the card then lengthens it downwards instead of
 * moving the whole card, and on a phone the keyboard cannot push it out of view. These pages sit
 * outside AppLayout, so they bring its router-aware Astryx links themselves.
 */
export function PublicPage({ children, width = 400 }: { children: ReactNode; width?: number }) {
  return (
    <LinkProvider component={RouterLink}>
      <main className="flex min-h-dvh flex-col items-center px-4 pb-10 pt-12 sm:pt-[max(4rem,12vh)]">
        <div className="flex w-full flex-col gap-4" style={{ maxWidth: width }}>
          <PicsouWordmark className="mb-4 h-8 self-center" />
          {children}
        </div>
      </main>
    </LinkProvider>
  )
}

/** The card of a public page: its one title, a sentence under it, then the task. */
export function PublicCard({
  title,
  subtitle,
  children,
}: {
  title: string
  subtitle?: ReactNode
  children?: ReactNode
}) {
  return (
    <Card padding={6}>
      <div className="flex flex-col gap-6">
        <header className="flex flex-col gap-1.5 text-center">
          <Heading level={1}>{title}</Heading>
          {subtitle && <Text color="secondary">{subtitle}</Text>}
        </header>
        {children}
      </div>
    </Card>
  )
}
