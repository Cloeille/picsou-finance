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
        <p className="text-[13px] text-muted-foreground mb-1" style={{ fontWeight: 500 }}>
          {resolvedSurtitle}
        </p>
      )}
      <h1 className="line-clamp-2 break-words text-balance text-[28px] text-foreground" style={{ fontWeight: 700, lineHeight: 1.2 }}>
        {title}
      </h1>
    </div>
  )

  const actionsBlock = actions && (
    <div className="flex shrink-0 flex-wrap items-center gap-2 sm:pt-6">{actions}</div>
  )

  if (!back) {
    return (
      <div className="mb-[var(--page-header-gap)] flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between sm:gap-4 md:min-h-[var(--page-header-height)]">
        {titleBlock}
        {actionsBlock}
      </div>
    )
  }

  return (
    <div className="mb-[var(--page-header-gap)] space-y-1.5 md:min-h-[var(--page-header-height)]">
      <div>
        <BackLink to={back.to} label={back.label} ignoreState={back.ignoreState} />
      </div>
      <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between sm:gap-4">
        {titleBlock}
        {actionsBlock}
      </div>
    </div>
  )
}
