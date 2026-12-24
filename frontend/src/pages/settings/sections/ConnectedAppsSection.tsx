import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { PlugsConnected, Prohibit } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { useConnectedApps, useRevokeConnectedApp } from '@/features/connectedApps/hooks'
import { formatApiError } from '@/lib/errors'
import { formatDate, formatSince } from '@/lib/utils'
import { ActionRow } from '../security/ActionRow'
import { scopeSummary } from './scope-summary'

/** The apps a member approved on the consent screen, each with what it may do and a way to cut it off. */
export function ConnectedAppsSection() {
  const { t } = useTranslation()
  const { data: apps, isLoading } = useConnectedApps()
  const revokeApp = useRevokeConnectedApp()

  const [revokingId, setRevokingId] = useState<string | null>(null)

  function handleRevoke() {
    if (revokingId == null) return
    revokeApp.mutate(revokingId, { onSuccess: () => setRevokingId(null) })
  }

  return (
    <Card padding={5}>
      <CardHeader title={t('connectedApps.sectionTitle')} help={t('connectedApps.sectionDescription')} />
      {isLoading ? (
        <Skeleton height={64} />
      ) : !Array.isArray(apps) || apps.length === 0 ? (
        <Text type="supporting" color="secondary">{t('connectedApps.empty')}</Text>
      ) : (
        <div className="@container divide-y divide-border">
          {apps.map((app) => (
            <ActionRow
              key={app.id}
              icon={PlugsConnected}
              label={app.clientName}
              description={
                <>
                  {scopeSummary(app.scopes, t).map((line) => (
                    <span key={line} className="block">{line}</span>
                  ))}
                  {/* When it was connected and when it was last used, one a line: joined by « · »,
                      the two read as one run. */}
                  <span className="block">{t('connectedApps.issued', { value: formatDate(app.issuedAt) })}</span>
                  <span className="block">
                    {app.lastUsedAt
                      ? t('connectedApps.lastUsed', { value: formatSince(app.lastUsedAt, t) })
                      : t('connectedApps.lastUsedNever')}
                  </span>
                </>
              }
            >
              <Button
                label={t('connectedApps.revoke')}
                icon={<Icon icon={Prohibit} />}
                variant="secondary"
                size="sm"
                // Several rows carry the same button: its name says which app loses its access.
                aria-label={t('connectedApps.revokeNamed', { name: app.clientName })}
                onClick={() => setRevokingId(app.id)}
                className="picsou-touch-hit"
              />
            </ActionRow>
          ))}
        </div>
      )}

      <ConfirmDialog
        open={revokingId !== null}
        onOpenChange={(o) => { if (!o) { setRevokingId(null); revokeApp.reset() } }}
        title={t('connectedApps.revokeTitle')}
        description={t('connectedApps.revokeDescription')}
        confirmLabel={t('connectedApps.revoke')}
        onConfirm={handleRevoke}
        loading={revokeApp.isPending}
        error={revokeApp.isError ? formatApiError(revokeApp.error, t) : undefined}
        variant="destructive"
      />
    </Card>
  )
}
