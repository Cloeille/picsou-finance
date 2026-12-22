import { useState } from 'react'
import { CaretDown } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { failureKey } from '@/features/sync/sidecar-errors'
import { ReportConnectorIssueButton } from './ReportConnectorIssueButton'
import {
  isReportableConnectorErrorCode,
  sanitizeConnectorErrorCode,
  type BankConnectorId,
  type ConnectorReportStep,
} from '@/lib/connector-report'

/** Only display a known code. Older servers can put arbitrary text in lastSyncError. */
function ConnectorErrorCode({ code }: { code?: string | null }) {
  const { t } = useTranslation()
  const [expanded, setExpanded] = useState(false)
  const safe = sanitizeConnectorErrorCode(code)
  if (safe === 'UNKNOWN') return null

  return (
    // The code is for a report, not for reading: folded under a quiet toggle, the ghost button
    // pulled back by its own padding so its words start where the message above does.
    <div className="-ms-2 flex flex-wrap items-center gap-x-2">
      <Button
        label={t('sync.failure.code')}
        variant="ghost"
        size="sm"
        aria-expanded={expanded}
        endContent={<Icon icon={CaretDown} size="sm" className={expanded ? 'rotate-180' : undefined} />}
        onClick={() => setExpanded(!expanded)}
      />
      {expanded && <Text type="supporting" color="secondary" wordBreak="break-all"><code>{safe}</code></Text>}
    </div>
  )
}

interface DiagnosticProps {
  code: string
  reconnect?: boolean
  statusUnavailable?: boolean
}

export function ConnectorDiagnostic({ code, reconnect = false, statusUnavailable = false }: DiagnosticProps) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col gap-1">
      <Text role="status" type="supporting">
        {statusUnavailable ? t('sync.failure.statusUnavailable') : t(`sync.failure.${failureKey(code, reconnect)}`)}
      </Text>
      <ConnectorErrorCode code={code} />
    </div>
  )
}

interface ConnectorErrorCardProps {
  message: string
  code?: string | null
  connectorId?: BankConnectorId
  /** Which call failed, for the report. Left out when unknown: a wrong step misleads triage. */
  step?: ConnectorReportStep | null
  onRetry?: () => void
}

/** A connector's refusal, with what can be done about it: report it, or try again. */
export function ConnectorErrorCard({ message, code, connectorId, step, onRetry }: ConnectorErrorCardProps) {
  const { t } = useTranslation()
  // The report button hides itself on an expected error: the banner must not keep an empty slot for it.
  const canReport = connectorId !== undefined && isReportableConnectorErrorCode(code)
  return (
    <Banner
      status="error"
      title={message}
      role="alert"
      description={<ConnectorErrorCode key={code} code={code} />}
      endContent={(canReport || onRetry) && (
        <span className="flex flex-wrap gap-2">
          {canReport && <ReportConnectorIssueButton connectorId={connectorId} errorCode={code} step={step} />}
          {onRetry && <Button label={t('common.retry')} variant="secondary" size="sm" onClick={onRetry} />}
        </span>
      )}
    />
  )
}
