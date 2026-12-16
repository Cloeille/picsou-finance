import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { BackLink, type BackLinkProps } from '@/components/shared/BackLink'
import { localeFromLanguage, todayLabel } from '@/lib/utils'

export type PageHeaderBack = Pick<BackLinkProps, 'to' | 'label' | 'ignoreState'>

interface PageHeaderProps {
  surtitle?: string
  title: string
  actions?: React.ReactNode
  back?: PageHeaderBack
}

export function PageHeader({ surtitle, title, actions, back }: PageHeaderProps) {
  const { i18n } = useTranslation()
  const [headerDate] = useState(() => new Date())
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const defaultSurtitle = todayLabel(locale, headerDate)
  const resolvedSurtitle = surtitle ?? defaultSurtitle

  const titleBlock = (
    <div className="min-w-0">
      {resolvedSurtitle && (
        <p className="text-[13px] font-medium text-muted-foreground mb-1">
          {resolvedSurtitle}
        </p>
      )}
      <h1 className="line-clamp-2 break-words text-balance text-[28px] font-bold leading-[1.2] text-foreground">
        {title}
      </h1>
    </div>
  )

  // The actions sit beside the title only from 40rem of header width, read from the header
  // itself (a container query). From 768px the sidebar leaves the content column about 420px,
  // and the old viewport `sm:` row gave the actions their full width first: an account's three
  // buttons crushed its title to a letter a line. `pt-6` lines the buttons up with the title,
  // under the surtitle, and only applies beside it.
  const actionsBlock = actions && (
    <div className="flex shrink-0 flex-wrap items-center gap-2 @[40rem]:pt-6">{actions}</div>
  )
  const row = 'flex flex-col gap-3 @[40rem]:flex-row @[40rem]:items-start @[40rem]:justify-between @[40rem]:gap-4'

  if (!back) {
    return (
      <div className="@container mb-[var(--page-header-gap)] md:min-h-[var(--page-header-height)]">
        <div className={row}>
          {titleBlock}
          {actionsBlock}
        </div>
      </div>
    )
  }

  return (
    <div className="@container mb-[var(--page-header-gap)] space-y-1.5 md:min-h-[var(--page-header-height)]">
      <div>
        <BackLink to={back.to} label={back.label} ignoreState={back.ignoreState} />
      </div>
      <div className={row}>
        {titleBlock}
        {actionsBlock}
      </div>
    </div>
  )
}
