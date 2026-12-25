import { Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Icon } from '@astryxdesign/core/Icon'
import { IconButton } from '@astryxdesign/core/IconButton'
import { CaretRight } from '@phosphor-icons/react'
import { isSaveDataEnabled } from '@/app/route-prefetch'
import { lazyWithRetry, runSpeculativePrefetch } from '@/lib/chunk-reload'
import { useAppStore } from '@/stores/app-store'
import {
  getLatestWhatsNew,
  resolveWhatsNewLocale,
} from '@/lib/whats-new-latest'

const loadWhatsNewDialog = () =>
  import('@/components/shared/WhatsNewDialog').then((m) => ({
    default: m.WhatsNewDialog,
  }))

const LazyWhatsNewDialog = lazyWithRetry(loadWhatsNewDialog)

let whatsNewPreloaded = false
function preloadWhatsNewDialog() {
  if (whatsNewPreloaded || isSaveDataEnabled()) return
  whatsNewPreloaded = true
  void runSpeculativePrefetch(loadWhatsNewDialog).catch(() => {
    whatsNewPreloaded = false
  })
}

const prefersReducedMotion = () =>
  window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false

/**
 * The release card at the foot of the menu. It stays until the reader closes it, and closing it
 * hides this version only: the next release brings the card back. The close button shows on
 * hover so a resting card stays quiet, but also on keyboard focus and on touch screens, where
 * hover does not exist, so nobody is left without a way to dismiss it.
 */
export function SidebarWhatsNewCard() {
  const { t, i18n } = useTranslation()
  const [open, setOpen] = useState(false)
  const [hasOpened, setHasOpened] = useState(false)
  // True while the card collapses after a close. The store already holds the dismissal, so a
  // transition that never ends (a hidden tab, a browser skipping it) leaves the card collapsed
  // and gone after a reload, never back on screen.
  const [closing, setClosing] = useState(false)
  const dismissedVersion = useAppStore((s) => s.dismissedWhatsNewVersion)
  const dismiss = useAppStore((s) => s.dismissWhatsNew)

  const latest = getLatestWhatsNew()
  const locale = resolveWhatsNewLocale(i18n.resolvedLanguage ?? i18n.language)

  if (dismissedVersion === latest.version && !closing) return null

  function handleOpen() {
    setHasOpened(true)
    setOpen(true)
  }

  function handleDismiss() {
    dismiss(latest.version)
    // With reduced motion there is no transition, so no transitionend to wait for.
    if (!prefersReducedMotion()) setClosing(true)
  }

  return (
    <>
      {/* Collapsing the row height (grid 1fr to 0fr) lets the account row below slide up
          instead of jumping when the card leaves. */}
      <div
        className={`grid transition-[grid-template-rows,opacity] duration-200 ease-out motion-reduce:transition-none ${closing ? 'grid-rows-[0fr] opacity-0' : 'grid-rows-[1fr]'}`}
        onTransitionEnd={(event) => {
          if (closing && event.propertyName === 'grid-template-rows') setClosing(false)
        }}
      >
        {/* Clipped only while collapsing: at rest, clipping would cut the focus ring, drawn
            outside the card, and the close button's touch area, which reaches past it. */}
        <div className={`min-h-0 ${closing ? 'overflow-hidden' : ''}`}>
          {/* The menu's colour behind the card: its hover is translucent, and the snow of the
              Christmas mode falls behind the menu. */}
          <div className="group relative mb-4 rounded-[var(--radius-container)] bg-background">
            <button
              type="button"
              onClick={handleOpen}
              onMouseEnter={preloadWhatsNewDialog}
              onFocus={preloadWhatsNewDialog}
              className="flex w-full flex-col gap-1 rounded-[var(--radius-container)] border border-[var(--color-border)] bg-[var(--color-background-surface)] px-3 pt-2.5 pb-3 text-left transition-colors hover:bg-[var(--color-overlay-hover)]"
            >
              {/* Right padding keeps the label clear of the close button that appears there. */}
              <span className="pr-7 text-xs font-semibold text-[var(--color-text-accent)]">
                {t('whatsNew.cardLabel', { version: latest.version })}
              </span>
              <span className="line-clamp-3 text-[13px] leading-snug text-[var(--color-text-secondary)]">
                {latest.summary[locale]}
              </span>
              <span className="mt-1 inline-flex items-center gap-0.5 text-[13px] font-medium text-[var(--color-text-primary)]">
                {t('whatsNew.readMore')}
                <CaretRight
                  aria-hidden="true"
                  className="size-3 transition-transform group-hover:translate-x-0.5 motion-reduce:transition-none"
                />
              </span>
            </button>
            <div className="picsou-hover-reveal absolute top-1 right-1">
              <IconButton
                label={t('whatsNew.dismiss')}
                icon={<Icon icon="close" />}
                variant="ghost"
                size="sm"
                className="picsou-touch-hit"
                onClick={handleDismiss}
              />
            </div>
          </div>
        </div>
      </div>

      {hasOpened && (
        <Suspense fallback={null}>
          <LazyWhatsNewDialog open={open} onOpenChange={setOpen} />
        </Suspense>
      )}
    </>
  )
}
