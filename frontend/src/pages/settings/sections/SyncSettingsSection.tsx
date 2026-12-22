import { Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { ArrowsClockwise, CaretRight, PlugsConnected } from '@phosphor-icons/react'
import { lazyWithRetry } from '@/lib/chunk-reload'
import { useAdminSettings } from '@/features/admin/hooks'
import { SyncScheduleSection } from '@/pages/admin/sections/SyncScheduleSection'

const SyncAllModal = lazyWithRetry(() =>
  import('@/components/sync/SyncAllModal').then((m) => ({ default: m.SyncAllModal })),
)

/**
 * Settings → Sync: the way to the connections page, which used to be reachable only from the
 * account menu or a reconnect prompt, a sync of every account, and, for an administrator, the
 * daily sync times, set here only.
 */
export function SyncSettingsSection({ isAdmin }: { isAdmin: boolean }) {
  const { t } = useTranslation()
  const [syncOpen, setSyncOpen] = useState(false)
  // A sync started in the modal (Revolut's account discovery) finishes in it: keep it mounted
  // until it ends even when the dialog is closed, as the dashboard does.
  const [activeSync, setActiveSync] = useState(false)
  const admin = useAdminSettings(isAdmin)

  return (
    <div className="flex flex-col gap-6">
      <Card padding={5}>
        <List edge="outset" hasDividers className="picsou-list-starts-card picsou-list-ends-card">
          {/* An app link carries where it was followed from, so the connections page returns here. */}
          <ListItem
            startContent={<Icon icon={PlugsConnected} />}
            label={<span>{t('sync.connections')}</span>}
            description={<span>{t('settings.sync.connectionsDescription')}</span>}
            endContent={<Icon icon={CaretRight} color="secondary" />}
            href="/sync"
          />
          <ListItem
            startContent={<Icon icon={ArrowsClockwise} />}
            label={<span>{t('settings.sync.syncNow')}</span>}
            description={<span>{t('settings.sync.syncNowDescription')}</span>}
            endContent={<Icon icon={CaretRight} color="secondary" />}
            onClick={() => setSyncOpen(true)}
          />
        </List>
      </Card>

      {isAdmin && admin.data && <SyncScheduleSection settings={admin.data.syncSchedule} />}

      {(syncOpen || activeSync) && (
        <Suspense fallback={null}>
          <SyncAllModal open={syncOpen} onOpenChange={setSyncOpen} onActiveSyncChange={setActiveSync} />
        </Suspense>
      )}
    </div>
  )
}
