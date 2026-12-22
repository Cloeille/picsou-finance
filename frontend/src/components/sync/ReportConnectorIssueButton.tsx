import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Bug } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { APP_VERSION } from '@/lib/app-version'
import {
  buildConnectorReport,
  isReportableConnectorErrorCode,
  type BankConnectorId,
  type ConnectorReportStep,
  type ConnectorRuntime,
} from '@/lib/connector-report'
import { isInsideDesktopShell } from '@/features/desktop/shell'
import { selectQuietDemo, useAppStore } from '@/stores/app-store'

export interface ReportConnectorIssueButtonProps {
  connectorId: BankConnectorId
  errorCode?: string | null
  /** The connector call that failed, when known. */
  step?: ConnectorReportStep | null
  /** Compact icon-only trigger for dense connection rows (e.g. Enable Banking failed rows). */
  iconOnly?: boolean
}

/**
 * Lets the user report a broken bank connector via a prefilled GitHub issue
 * link. Shows a confirmation dialog with the exact text that will be prefilled
 * before opening GitHub in a new tab; Picsou itself sends nothing. Renders nothing
 * on an expected user or session error, which is not a connector defect.
 */
export function ReportConnectorIssueButton({
  connectorId,
  errorCode,
  step,
  iconOnly = false,
}: ReportConnectorIssueButtonProps) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const quietDemo = useAppStore(selectQuietDemo)
  const desktopMode = useAppStore((s) => s.desktopMode) || isInsideDesktopShell()
  const runtime: ConnectorRuntime = desktopMode ? 'desktop' : 'web'

  const report = useMemo(
    () =>
      buildConnectorReport({
        connectorId,
        errorCode,
        step,
        appVersion: APP_VERSION,
        runtime,
      }),
    [connectorId, errorCode, step, runtime],
  )

  if (quietDemo || !isReportableConnectorErrorCode(errorCode)) return null

  return (
    <>
      {/* An Astryx button carries its own ink, so it reads the same on a red banner as on a card. */}
      <Button
        label={t('sync.reportProblem.action')}
        variant={iconOnly ? 'ghost' : 'secondary'}
        size="sm"
        icon={<Icon icon={Bug} />}
        isIconOnly={iconOnly}
        tooltip={iconOnly ? t('sync.reportProblem.action') : undefined}
        onClick={() => setOpen(true)}
      />

      <Dialog isOpen={open} onOpenChange={setOpen} width={560} padding={6} purpose="info">
        {open && (
          <DialogLayout
            title={t('sync.reportProblem.dialogTitle')}
            subtitle={t('sync.reportProblem.dialogDescription')}
            onClose={() => setOpen(false)}
            footer={
              <DialogActions>
                <Button label={t('common.cancel')} variant="secondary" onClick={() => setOpen(false)} className="picsou-touch-hit" />
                {/* The dialog stays open on this click: closing it would unmount the anchor
                    before the browser, or the desktop WebView, has followed it. */}
                <Button
                  label={t('sync.reportProblem.openGithub')}
                  variant="primary"
                  href={report.url}
                  target="_blank"
                  rel="noopener noreferrer"
                  endContent={<Icon icon="externalLink" />}
                  className="picsou-touch-hit"
                />
              </DialogActions>
            }
          >
            {/* The exact text GitHub will be given, so nothing leaves Picsou unseen. */}
            <div className="flex flex-col gap-3 rounded-[var(--radius-container)] border border-[var(--color-border)] bg-[var(--color-background-muted)] p-4">
              <div className="flex flex-col gap-1">
                <Text type="label" color="secondary">{t('sync.reportProblem.titleLabel')}</Text>
                <Text data-testid="connector-report-title" className="break-words">{report.title}</Text>
              </div>
              <div className="flex flex-col gap-1">
                <Text type="label" color="secondary">{t('sync.reportProblem.bodyLabel')}</Text>
                <pre data-testid="connector-report-body" className="whitespace-pre-wrap break-words font-sans text-sm text-[var(--color-text-primary)]">
                  {report.body}
                </pre>
              </div>
            </div>
            <Text type="supporting" color="secondary">{t('sync.reportProblem.privacyNote')}</Text>
          </DialogLayout>
        )}
      </Dialog>
    </>
  )
}
