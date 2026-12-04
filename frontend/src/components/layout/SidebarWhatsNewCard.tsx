import { Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowUpRight } from '@phosphor-icons/react'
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

export function SidebarWhatsNewCard() {
  const { t, i18n } = useTranslation()
  const [open, setOpen] = useState(false)
  const [hasOpened, setHasOpened] = useState(false)
  const lastSeen = useAppStore((s) => s.lastSeenWhatsNewVersion)
  const markSeen = useAppStore((s) => s.markWhatsNewSeen)

  const latest = getLatestWhatsNew()
  const locale = resolveWhatsNewLocale(i18n.resolvedLanguage ?? i18n.language)
  const hasUnread = lastSeen !== latest.version

  function handleOpen() {
    markSeen(latest.version)
    setHasOpened(true)
    setOpen(true)
  }

  return (
    <div className="mb-2">
      <button
        type="button"
        onClick={handleOpen}
        onMouseEnter={preloadWhatsNewDialog}
        onFocus={preloadWhatsNewDialog}
        className="group flex w-full cursor-pointer flex-col gap-2.5 rounded-xl border border-border/60 bg-muted/50 px-3 py-3 text-left transition-colors hover:bg-muted/80"
      >
        <div className="flex w-full items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1.5">
            <span className="rounded-md border border-border/60 bg-background/80 px-1.5 py-0.5 text-[11px] font-medium tabular-nums text-muted-foreground">
              v{latest.version}
            </span>
            {hasUnread && (
              <span
                className="size-1.5 shrink-0 rounded-full bg-primary"
                aria-hidden="true"
              />
            )}
          </span>
          <ArrowUpRight
            className="size-3.5 shrink-0 text-muted-foreground transition-transform group-hover:translate-x-0.5 group-hover:-translate-y-0.5 group-hover:text-foreground"
            aria-hidden="true"
          />
        </div>
        <div className="space-y-1">
          <p className="text-sm font-semibold leading-snug text-foreground">
            {t('whatsNew.cardTitle', { version: latest.version })}
          </p>
          <p className="line-clamp-3 text-xs leading-relaxed text-muted-foreground">
            {latest.summary[locale]}
          </p>
        </div>
      </button>

      {hasOpened && (
        <Suspense fallback={null}>
          <LazyWhatsNewDialog open={open} onOpenChange={setOpen} />
        </Suspense>
      )}
    </div>
  )
}
