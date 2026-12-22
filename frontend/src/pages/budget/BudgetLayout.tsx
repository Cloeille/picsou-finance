import { useLayoutEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { Outlet, useLocation } from 'react-router'
import { Badge } from '@astryxdesign/core/Badge'
import { Tab, TabList } from '@astryxdesign/core/TabList'
import { VisuallyHidden } from '@astryxdesign/core/VisuallyHidden'
import { PageHeader } from '@/components/shared/PageHeader'
import { useUncategorized } from '@/features/budget/hooks'
import { BUDGET_NAV, budgetPath, budgetSectionFor } from './budget-nav'
import { BudgetPeriodProvider } from './BudgetPeriodContext'

/**
 * Scrolls `strip` alone so `tab` shows whole inside its inline scroll padding, like Astryx's own
 * reveal (not exported). `scrollIntoView` would also scroll the page up when the strip is out
 * of sight.
 */
function revealInStrip(strip: HTMLElement, tab: HTMLElement) {
  const stripBox = strip.getBoundingClientRect()
  const box = tab.getBoundingClientRect()
  const inset = parseFloat(getComputedStyle(strip).scrollPaddingLeft) || 0
  const pastEnd = box.right - (stripBox.right - inset)
  const pastStart = box.left - (stripBox.left + inset)
  const delta = pastEnd > 0 ? pastEnd : pastStart < 0 ? pastStart : 0
  if (delta !== 0) strip.scrollBy({ left: delta, behavior: 'instant' })
}

/**
 * Shell for the whole Budget section. Uses nested routes (`/budget`, `/budget/transactions`, …)
 * so each tab is deep-linkable, lazily code-split and back-button friendly.
 */
export function BudgetLayout() {
  const { t } = useTranslation()
  const location = useLocation()
  const { data: uncategorized } = useUncategorized()
  const toReview = uncategorized?.length ?? 0

  // On a phone the strip scrolls, and the TabList reveals the current tab once laid out. The
  // count arrives later and widens "Operations", which pushed a tab after it out of the strip
  // ("Envelopes" cut at 375 px). Reveal it again whenever the count's width can change.
  const rootRef = useRef<HTMLDivElement>(null)
  const countWidth = toReview > 0 ? String(toReview).length : 0
  const revealedForWidth = useRef(countWidth)
  useLayoutEffect(() => {
    if (revealedForWidth.current === countWidth) return
    revealedForWidth.current = countWidth
    const current = rootRef.current?.querySelector<HTMLElement>('nav a[aria-current]')
    const strip = current?.closest<HTMLElement>('.astryx-tab-strip')
    if (current && strip) revealInStrip(strip, current)
  }, [countWidth])

  return (
    <div ref={rootRef} className="flex flex-col space-y-6">
      <PageHeader title={t('budget.title')} />

      {/* A navigation strip, not a tablist: each tab is a link to its own address, which the
          router changes, so `onChange` has nothing left to do. On a phone the strip scrolls
          sideways and keeps the current tab in view. `outsetStart` puts the first label on the
          title's line, its hover paint in the gutter; the page's plain div gives the gutter. */}
      <TabList
        value={budgetSectionFor(location.pathname)}
        onChange={() => {}}
        aria-label={t('budget.title')}
        edge="outsetStart"
        hasDivider
        className="[--container-padding-inline-start:1rem]"
      >
        {BUDGET_NAV.map(({ section, to, labelKey, badge }) => (
          <Tab
            key={section}
            value={section}
            label={t(labelKey)}
            href={budgetPath(to)}
            endContent={
              // The count alone would read "Operations 3": a screen reader hears what it counts.
              badge && toReview > 0 ? (
                <>
                  <Badge label={toReview} aria-hidden />
                  <VisuallyHidden>{t('budget.transactions.toReviewCount', { count: toReview })}</VisuallyHidden>
                </>
              ) : undefined
            }
          />
        ))}
      </TabList>

      {/* Provider mounts outside the keyed div so the anchor survives tab switches.
          The keyed div still remounts per path (entrance animation, local page state reset)
          but BudgetPeriodProvider stays alive for the whole /budget section. */}
      <BudgetPeriodProvider>
        <div key={location.pathname} className="animate-in fade-in-0 slide-in-from-bottom-1 duration-300">
          <Outlet />
        </div>
      </BudgetPeriodProvider>
    </div>
  )
}
