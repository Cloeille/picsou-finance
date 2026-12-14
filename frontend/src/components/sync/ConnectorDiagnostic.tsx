import { useState } from 'react'
import { CaretDown, Warning } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { failureKey } from '@/features/sync/sidecar-errors'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { ReportConnectorIssueButton } from './ReportConnectorIssueButton'
import { sanitizeConnectorErrorCode, type BankConnectorId } from '@/lib/connector-report'

/** Only display a known code. Older servers can put arbitrary text in lastSyncError. */
function ConnectorErrorCode({ code }: { code?: string | null }) {
  const { t } = useTranslation()
  const [expanded, setExpanded] = useState(false)
  const safe = sanitizeConnectorErrorCode(code)
  if (safe === 'UNKNOWN') return null

  return (
    <div className="mt-1 flex flex-wrap items-center gap-x-2">
      <Button
        type="button" variant="ghost" size="xs" className="-ml-1 px-1 text-muted-foreground"
        aria-expanded={expanded} onClick={() => setExpanded(!expanded)}
      >
        {t('sync.failure.code')}
        <CaretDown aria-hidden="true" className={expanded ? 'rotate-180' : undefined} />
      </Button>
      {expanded && <code className="break-all text-xs text-muted-foreground">{safe}</code>}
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
    <div className="mt-2">
      <p role="status" className="text-sm text-foreground">
        {statusUnavailable ? t('sync.failure.statusUnavailable') : t(`sync.failure.${failureKey(code, reconnect)}`)}
      </p>
      <ConnectorErrorCode code={code} />
    </div>
  )
}

interface ConnectorErrorCardProps {
  message: string
  code?: string | null
  connectorId?: BankConnectorId
  onRetry?: () => void
}

export function ConnectorErrorCard({ message, code, connectorId, onRetry }: ConnectorErrorCardProps) {
  const { t } = useTranslation()
  return (
    <Card size="sm" className="border-destructive/30">
      <CardContent className="flex flex-wrap items-center gap-3">
        <Warning aria-hidden="true" className="size-5 shrink-0 text-destructive" />
        <div className="min-w-0 flex-1 basis-48">
          <p role="alert" className="text-sm text-destructive">{message}</p>
          <ConnectorErrorCode key={code} code={code} />
        </div>
        {connectorId && <ReportConnectorIssueButton connectorId={connectorId} errorCode={code} />}
        {onRetry && (
          <Button type="button" variant="outline" size="sm" onClick={onRetry}>{t('common.retry')}</Button>
        )}
      </CardContent>
    </Card>
  )
}
