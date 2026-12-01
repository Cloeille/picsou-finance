import { Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useNavigate } from 'react-router'
import { ArrowsClockwise, CaretRight, PlugsConnected } from '@phosphor-icons/react'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { buildBackState } from '@/lib/back-navigation'
import { useAdminSettings } from '@/features/admin/hooks'
import { SyncScheduleSection } from '@/pages/admin/sections/SyncScheduleSection'

const SyncAllModal = lazyWithRetry(() =>
  import('@/components/sync/SyncAllModal').then((m) => ({ default: m.SyncAllModal })),
)

function LinkCard({ icon, title, description, onClick }: {
  icon: React.ReactNode
  title: string
  description: string
  onClick: () => void
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="group flex items-center gap-4 rounded-xl border border-border/60 bg-card p-5 text-left transition-colors hover:bg-muted/35"
    >
      <span className="inline-flex size-10 shrink-0 items-center justify-center rounded-lg bg-muted text-foreground">
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <p className="text-base font-semibold text-foreground">{title}</p>
        <p className="mt-0.5 text-sm text-muted-foreground">{description}</p>
      </div>
      <CaretRight className="size-4 shrink-0 text-muted-foreground transition-transform group-hover:translate-x-0.5" aria-hidden="true" />
    </button>
  )
}

/**
 * Settings → Sync: the way to the connections page, which used to be reachable only from the
 * account menu or a reconnect prompt, a sync of every account, and, for an administrator, the
 * daily sync times.
 */
export function SyncSettingsSection({ isAdmin }: { isAdmin: boolean }) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const location = useLocation()
  const [syncOpen, setSyncOpen] = useState(false)
  const admin = useAdminSettings(isAdmin)

  return (
    <div className="space-y-6">
      <div className="grid gap-4 sm:grid-cols-2">
        <LinkCard
          icon={<PlugsConnected className="size-5" aria-hidden="true" />}
          title={t('settings.sync.connections')}
          description={t('settings.sync.connectionsDescription')}
          onClick={() => navigate('/sync', { state: buildBackState(location) })}
        />
        <LinkCard
          icon={<ArrowsClockwise className="size-5" aria-hidden="true" />}
          title={t('settings.sync.syncNow')}
          description={t('settings.sync.syncNowDescription')}
          onClick={() => setSyncOpen(true)}
        />
      </div>

      {isAdmin && admin.data && <SyncScheduleSection settings={admin.data.syncSchedule} />}

      {syncOpen && (
        <Suspense fallback={null}>
          <SyncAllModal open={syncOpen} onOpenChange={setSyncOpen} />
        </Suspense>
      )}
    </div>
  )
}
