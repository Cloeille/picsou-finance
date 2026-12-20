import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Archive, DownloadSimple, FileZip } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { ssoErrorMessage } from '@/features/sso/errors'
import { useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import { ExportArchiveDialog } from '../security/ExportArchiveDialog'
import { ExportDataDialog } from '../security/ExportDataDialog'
import { useReturnArrival } from '../security/settings-return'

type ExportAction = 'export' | 'archive'

function parseExportResume(value: string | null): ExportAction | null {
  return value === 'export' || value === 'archive' ? value : null
}

interface OpenDialog {
  action: ExportAction
  /** Reopened on the way back from the IdP re-authentication, so already confirmed. */
  resumed: boolean
}

/**
 * What can be taken out of Picsou: the member's own data, and for an administrator the encrypted
 * archive that moves the whole instance (data, settings, bank connections, encryption key) to
 * another install. The archive is not offered in demo mode, where no server can build it.
 */
export function DataExportCard() {
  const { t } = useTranslation()
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const demoMode = useAppStore((s) => s.demoMode)
  const arrival = useReturnArrival(parseExportResume)
  const [dialog, setDialog] = useState<OpenDialog | null>(() =>
    arrival.kind === 'resume' ? { action: arrival.action, resumed: true } : null,
  )
  const cardRef = useRef<HTMLDivElement>(null)

  // The card sits below the household and the deleted accounts: bring the refusal into view.
  useEffect(() => {
    if (arrival.kind === 'ssoError') cardRef.current?.scrollIntoView({ block: 'start' })
  }, [arrival])

  const closeDialog = (open: boolean) => {
    if (!open) setDialog(null)
  }

  return (
    <div ref={cardRef}>
      <Card padding={5}>
        <CardHeader title={t('settings.dataExport.title')} />
        {arrival.kind === 'ssoError' && (
          <div className="pb-3">
            <Banner status="error" title={ssoErrorMessage(t, arrival.code)} role="alert" />
          </div>
        )}
        <List edge="outset" hasDividers className="picsou-list-ends-card">
          <ListItem
            startContent={<Icon icon={FileZip} />}
            label={<span>{t('settings.exportButton')}</span>}
            description={<span>{t('settings.exportShortDesc')}</span>}
            endContent={<Icon icon={DownloadSimple} color="secondary" />}
            onClick={() => setDialog({ action: 'export', resumed: false })}
          />
          {isAdmin && !demoMode && (
            <ListItem
              startContent={<Icon icon={Archive} />}
              label={<span>{t('settings.archive.button')}</span>}
              description={<span>{t('settings.archive.cardDescription')}</span>}
              endContent={<Icon icon={DownloadSimple} color="secondary" />}
              onClick={() => setDialog({ action: 'archive', resumed: false })}
            />
          )}
        </List>
      </Card>

      <ExportDataDialog
        open={dialog?.action === 'export'}
        onOpenChange={closeDialog}
        resumed={dialog?.action === 'export' && dialog.resumed}
      />
      {isAdmin && !demoMode && (
        <ExportArchiveDialog
          open={dialog?.action === 'archive'}
          onOpenChange={closeDialog}
          resumed={dialog?.action === 'archive' && dialog.resumed}
        />
      )}
    </div>
  )
}
