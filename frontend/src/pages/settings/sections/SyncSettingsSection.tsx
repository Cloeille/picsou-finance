import { Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'
import { ArrowsClockwise, CaretRight, PlugsConnected } from '@phosphor-icons/react'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { buildBackState } from '@/lib/back-navigation'
import { useAdminSettings } from '@/features/admin/hooks'
import { SyncScheduleSection } from '@/pages/admin/sections/SyncScheduleSection'

const SyncAllModal = lazyWithRetry(() =>
  import('@/components/sync/SyncAllModal').then((m) => ({ default: m.SyncAllModal })),
)

const CARD_CLASS =
  'group flex items-center gap-4 rounded-xl border border-border/60 bg-card p-5 text-left transition-colors hover:bg-muted/35'

function CardBody({ icon, title, description }: {
  icon: React.ReactNode
  title: string
  description: string
}) {
  return (
    <>
      <span className="inline-flex size-10 shrink-0 items-center justify-center rounded-lg bg-muted text-foreground">
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <p className="text-base font-semibold text-foreground">{title}</p>
        <p className="mt-0.5 text-sm text-muted-foreground">{description}</p>
      </div>
      <CaretRight className="size-4 shrink-0 text-muted-foreground transition-transform group-hover:translate-x-0.5" aria-hidden="true" />
    </>
  )
}

/**
 * Settings → Sync: the way to the connections page, which used to be reachable only from the
 * account menu or a reconnect prompt, a sync of every account, and, for an administrator, the
 * daily sync times.
 */
export function SyncSettingsSection({ isAdmin }: { isAdmin: boolean }) {
  const { t } = useTranslation()
  const location = useLocation()
  const [syncOpen, setSyncOpen] = useState(false)
  // A sync started in the modal (Revolut's account discovery) finishes in it: keep it mounted
  // until it ends even when the dialog is closed, as the dashboard does.
  const [activeSync, setActiveSync] = useState(false)
  const admin = useAdminSettings(isAdmin)

  return (
    <div className="space-y-6">
      <div className="grid gap-4 sm:grid-cols-2">
        <Link to="/sync" state={buildBackState(location)} className={CARD_CLASS}>
          <CardBody
            icon={<PlugsConnected className="size-5" aria-hidden="true" />}
            title={t('settings.sync.connections')}
            description={t('settings.sync.connectionsDescription')}
          />
        </Link>
        <button type="button" onClick={() => setSyncOpen(true)} className={CARD_CLASS}>
          <CardBody
            icon={<ArrowsClockwise className="size-5" aria-hidden="true" />}
            title={t('settings.sync.syncNow')}
            description={t('settings.sync.syncNowDescription')}
          />
        </button>
      </div>

      {isAdmin && admin.data && <SyncScheduleSection settings={admin.data.syncSchedule} />}

      {(syncOpen || activeSync) && (
        <Suspense fallback={null}>
          <SyncAllModal open={syncOpen} onOpenChange={setSyncOpen} onActiveSyncChange={setActiveSync} />
        </Suspense>
      )}
    </div>
  )
}
