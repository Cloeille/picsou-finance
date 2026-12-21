import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowsClockwise, Plus, Trash } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { StatusDot } from '@astryxdesign/core/StatusDot'
import { Text } from '@astryxdesign/core/Text'
import { formatDate } from '@/lib/utils'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ErrorState } from '@/components/shared/ErrorState'
import { CryptoExchangeForm } from '@/components/sync/CryptoExchangeForm'
import {
  useCryptoExchangeStatuses,
  useSyncCryptoExchange,
  useRemoveCryptoExchange,
} from '@/features/sync/hooks'
import { EXCHANGE_NAMES } from '@/features/sync/crypto-names'
import { useInlineFormFocus } from '@/hooks/use-inline-form-focus'
import { extractErrorMessage } from '@/lib/errors'

export function CryptoExchangeTab() {
  const { t } = useTranslation()
  const { data: exchanges, isLoading, error, refetch } = useCryptoExchangeStatuses()
  const syncMutation = useSyncCryptoExchange()
  const removeMutation = useRemoveCryptoExchange()

  const [showAddForm, setShowAddForm] = useState(false)
  const [removingId, setRemovingId] = useState<number | null>(null)
  const { openerRef, formRef } = useInlineFormFocus(showAddForm)

  function handleRemove() {
    if (removingId == null) return
    removeMutation.mutate(removingId, {
      onSuccess: () => setRemovingId(null),
    })
  }

  if (isLoading) {
    return (
      <div role="status" aria-label={t('common.loading')} className="max-w-2xl">
        <Skeleton height={136} />
      </div>
    )
  }

  if (error) {
    return (
      <ErrorState messageOnly message={extractErrorMessage(error)} onRetry={() => refetch()} />
    )
  }

  return (
    <div className="flex max-w-2xl flex-col gap-4">
      {showAddForm ? (
        <Card padding={5}>
          <div ref={formRef}>
            <CryptoExchangeForm
              variant="page"
              onSuccess={() => setShowAddForm(false)}
              onCancel={() => setShowAddForm(false)}
            />
          </div>
        </Card>
      ) : (
        <div>
          <Button
            ref={openerRef}
            label={t('sync.exchanges.add')}
            variant="primary"
            icon={<Icon icon={Plus} />}
            onClick={() => setShowAddForm(true)}
          />
        </div>
      )}

      <Card padding={5}>
        {!exchanges || exchanges.length === 0 ? (
          <Text type="supporting" color="secondary">{t('sync.exchanges.noExchanges')}</Text>
        ) : (
          <List density="compact" edge="outset" hasDividers>
            {exchanges.map(exchange => {
              const connected = exchange.status === 'CONNECTED'
              const details = [
                // Connected is the normal state, not worth a word on every row; anything else is.
                connected ? null : t(`sync.connectionStatus.${exchange.status}`, { defaultValue: exchange.status }),
                exchange.region
                  ? `${t('common.labelColon', { label: t('sync.exchanges.region') })} ${t(`sync.exchanges.regions.${exchange.region}`, { defaultValue: exchange.region })}`
                  : null,
                exchange.lastSyncedAt
                  ? `${t('common.labelColon', { label: t('sync.exchanges.lastSync') })} ${formatDate(exchange.lastSyncedAt)}`
                  : null,
              ].filter(Boolean).join(' · ')
              return (
                <ListItem
                  key={exchange.id}
                  label={
                    <span className="flex items-center gap-1.5">
                      {!connected && (
                        <span aria-hidden className="flex">
                          <StatusDot variant="error" label={t(`sync.connectionStatus.${exchange.status}`, { defaultValue: exchange.status })} />
                        </span>
                      )}
                      {EXCHANGE_NAMES[exchange.exchangeType] ?? exchange.exchangeType}
                    </span>
                  }
                  // A node, not a string: Astryx cuts a string to one line, and the region with
                  // the date runs past a phone's width.
                  description={details ? <span>{details}</span> : undefined}
                  endContent={
                    <div className="flex items-center gap-1">
                      <Button
                        label={t('sync.exchanges.sync')}
                        icon={<Icon icon={ArrowsClockwise} />}
                        isIconOnly
                        variant="ghost"
                        size="sm"
                        isLoading={syncMutation.isPending && syncMutation.variables === exchange.id}
                        isDisabled={syncMutation.isPending}
                        onClick={() => syncMutation.mutate(exchange.id)}
                      />
                      <Button
                        label={t('sync.exchanges.remove')}
                        icon={<Icon icon={Trash} />}
                        isIconOnly
                        variant="ghost"
                        size="sm"
                        onClick={() => setRemovingId(exchange.id)}
                      />
                    </div>
                  }
                />
              )
            })}
          </List>
        )}
      </Card>

      <ConfirmDialog
        open={removingId != null}
        onOpenChange={open => !open && setRemovingId(null)}
        title={t('sync.exchanges.remove')}
        description={t('sync.exchanges.removeConfirm')}
        onConfirm={handleRemove}
        loading={removeMutation.isPending}
      />
    </div>
  )
}
