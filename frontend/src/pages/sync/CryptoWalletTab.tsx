import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowsClockwise, Plus, Trash } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import {
  useCryptoWallets,
  useRemoveCryptoWallet,
  useSyncCryptoWallet,
} from '@/features/sync/hooks'
import { CHAIN_NAMES } from '@/features/sync/crypto-names'
import { formatDate } from '@/lib/utils'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ErrorState } from '@/components/shared/ErrorState'
import { CryptoWalletForm } from '@/components/sync/CryptoWalletForm'
import { useInlineFormFocus } from '@/hooks/use-inline-form-focus'
import { extractErrorMessage, formatApiError } from '@/lib/errors'

/** Enough of an address to tell two apart, short enough for a phone's row. */
function truncateAddress(address: string): string {
  if (address.length <= 12) return address
  return `${address.slice(0, 8)}…${address.slice(-4)}`
}

export function CryptoWalletTab() {
  const { t } = useTranslation()
  const { data: wallets, isLoading, error, refetch } = useCryptoWallets()
  const syncMutation = useSyncCryptoWallet()
  const removeMutation = useRemoveCryptoWallet()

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
            <CryptoWalletForm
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
            label={t('sync.wallets.add')}
            variant="primary"
            icon={<Icon icon={Plus} />}
            onClick={() => setShowAddForm(true)}
          />
        </div>
      )}

      <Card padding={5}>
        {!wallets || wallets.length === 0 ? (
          <Text type="supporting" color="secondary">{t('sync.wallets.noWallets')}</Text>
        ) : (
          <List density="compact" edge="outset" hasDividers>
            {wallets.map(wallet => {
              const chain = CHAIN_NAMES[wallet.chain] ?? wallet.chain
              const details = [
                // Without a label of its own the row is named by its network, said once.
                wallet.label ? chain : null,
                truncateAddress(wallet.address),
                wallet.lastSyncedAt
                  ? `${t('common.labelColon', { label: t('sync.wallets.lastSync') })} ${formatDate(wallet.lastSyncedAt)}`
                  : null,
              ].filter(Boolean).join(' · ')
              // Both conditions are required: `variables` holds the last-synced id and survives
              // until reset, so isError alone would mark every row.
              const syncFailed = syncMutation.isError && syncMutation.variables === wallet.id
              return (
                <ListItem
                  key={wallet.id}
                  label={wallet.label || chain}
                  // A node, not a string: Astryx cuts a string to one line, and a failed sync
                  // adds its reason under the address.
                  description={
                    <span className="flex flex-col gap-0.5">
                      <span>{details}</span>
                      {syncFailed && (
                        <span role="alert" className="text-destructive">
                          {formatApiError(syncMutation.error, t, 'sync.wallets.syncError')}
                        </span>
                      )}
                    </span>
                  }
                  endContent={
                    <div className="flex items-center gap-1">
                      <Button
                        label={t('sync.wallets.sync')}
                        icon={<Icon icon={ArrowsClockwise} />}
                        isIconOnly
                        variant="ghost"
                        size="sm"
                        isLoading={syncMutation.isPending && syncMutation.variables === wallet.id}
                        // Every row waits while any sync is in flight, deliberately. One shared
                        // mutation drives all rows, so starting a second sync before the first
                        // settles overwrites `variables` -- and the error above keys on it, so
                        // wallet A's failure would surface under wallet B.
                        isDisabled={syncMutation.isPending}
                        onClick={() => syncMutation.mutate(wallet.id)}
                      />
                      <Button
                        label={t('sync.wallets.remove')}
                        icon={<Icon icon={Trash} />}
                        isIconOnly
                        variant="ghost"
                        size="sm"
                        onClick={() => setRemovingId(wallet.id)}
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
        // ConfirmDialog renders `error` and stays open; per its contract the parent owns
        // clearing it, so reset on close or a stale failure greets the next deletion.
        onOpenChange={open => {
          if (!open) {
            setRemovingId(null)
            removeMutation.reset()
          }
        }}
        title={t('sync.wallets.remove')}
        description={t('sync.wallets.removeConfirm')}
        onConfirm={handleRemove}
        loading={removeMutation.isPending}
        error={
          removeMutation.isError
            ? formatApiError(removeMutation.error, t, 'sync.wallets.removeError')
            : undefined
        }
      />
    </div>
  )
}
