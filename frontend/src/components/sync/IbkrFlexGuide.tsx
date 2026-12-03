import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { CaretDown, Warning } from '@phosphor-icons/react'
import { cn } from '@/lib/utils'

/** The Flex Query settings the IBKR sync reads, in Client Portal's order. */
const STEPS = ['open', 'openPositions', 'accountInformation', 'delivery', 'token'] as const

/**
 * How to build the Flex Query, collapsed by default and shown connected or not: a query missing a
 * field (Account ID above all) syncs without an error but files the positions wrongly.
 */
export function IbkrFlexGuide() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)

  return (
    <div className="mx-auto max-w-lg rounded-lg border border-border/60 bg-muted/20">
      <button
        type="button"
        aria-expanded={open}
        aria-controls="ibkr-flex-guide"
        onClick={() => setOpen((v) => !v)}
        className="flex w-full cursor-pointer items-center justify-between gap-2 px-3.5 py-2.5 text-left text-sm font-medium text-muted-foreground transition-colors hover:text-foreground"
      >
        <span>{t('sync.ibkr.guide.title')}</span>
        <CaretDown
          className={cn('size-4 shrink-0 text-muted-foreground transition-transform duration-150', open && 'rotate-180')}
          aria-hidden="true"
        />
      </button>
      {open && (
        <div id="ibkr-flex-guide" className="space-y-3 border-t border-border/60 px-3.5 py-3 text-sm">
          <ol className="list-decimal space-y-2 pl-5 text-muted-foreground">
            {STEPS.map((step) => (
              <li key={step}>{t(`sync.ibkr.guide.${step}`)}</li>
            ))}
          </ol>
          <p className="flex items-start gap-2 text-muted-foreground">
            <Warning className="mt-0.5 size-4 shrink-0" />
            <span>{t('sync.ibkr.guide.accountIdWarning')}</span>
          </p>
        </div>
      )}
    </div>
  )
}
