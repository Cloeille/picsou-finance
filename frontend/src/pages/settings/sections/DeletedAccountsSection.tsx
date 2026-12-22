import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { ArrowCounterClockwise } from '@phosphor-icons/react'
import { ErrorState } from '@/components/shared/ErrorState'
import { useDeletedAccounts, useRestoreAccount } from '@/features/accounts/hooks'
import { formatApiError, getErrorCode } from '@/lib/errors'
import { formatDate, getLocale } from '@/lib/utils'
import type { DeletedAccount } from '@/types/api'

function sourceLabel(account: DeletedAccount, manualFallback: string): string {
  const institution = account.institutionName?.trim()
  if (institution) return institution
  const provider = account.provider?.trim()
  if (provider) return provider
  return manualFallback
}

export function DeletedAccountsSection() {
  const { t } = useTranslation()
  const { data: accounts, isLoading, isError, refetch } = useDeletedAccounts()
  const restoreAccount = useRestoreAccount()
  const [restoringId, setRestoringId] = useState<number | null>(null)
  const [restoreError, setRestoreError] = useState<string | null>(null)

  function handleRestore(account: DeletedAccount) {
    setRestoreError(null)
    setRestoringId(account.id)
    restoreAccount.mutate(account.id, {
      onSuccess: () => {
        setRestoringId(null)
        toast.success(t('settings.deletedAccounts.restored', { name: account.name }))
      },
      onError: (err: unknown) => {
        setRestoringId(null)
        setRestoreError(
          getErrorCode(err) === 'ACCOUNT_RESTORE_DUPLICATE'
            ? t('settings.deletedAccounts.duplicateError')
            : getErrorCode(err) === 'ACCOUNT_RESTORE_WALLET_REMOVED'
              ? t('settings.deletedAccounts.walletRemovedError')
              : formatApiError(err, t, 'settings.deletedAccounts.restoreError'),
        )
      },
    })
  }

  if (isLoading) return <Skeleton height={56} />

  if (isError) {
    return <ErrorState messageOnly message={t('settings.deletedAccounts.loadError')} onRetry={() => void refetch()} />
  }

  if (!Array.isArray(accounts) || accounts.length === 0) {
    return <Text type="supporting" color="secondary">{t('settings.deletedAccounts.empty')}</Text>
  }

  const locale = getLocale()

  return (
    <div className="flex flex-col gap-3">
      {restoreError && (
        <Banner
          status="error"
          title={restoreError}
          role="alert"
          isDismissable
          dismissLabel={t('common.close')}
          onDismiss={() => setRestoreError(null)}
        />
      )}

      <List edge="outset" hasDividers>
        {accounts.map((account) => (
          <ListItem
            key={account.id}
            label={<span className="break-words">{account.name}</span>}
            // Where it came from and when it was deleted, one a line: joined by « · », the two
            // read as one run.
            description={
              <span className="flex flex-col">
                <span>{sourceLabel(account, t('settings.deletedAccounts.manual'))}</span>
                <span>{t('settings.deletedAccounts.deletedOn', { date: formatDate(account.deletedAt, locale) })}</span>
              </span>
            }
            endContent={
              <Button
                label={t('settings.deletedAccounts.restore')}
                icon={<Icon icon={ArrowCounterClockwise} />}
                variant="secondary"
                size="sm"
                isLoading={restoreAccount.isPending && restoringId === account.id}
                // One restore at a time: two at once could both claim the same bank connection.
                isDisabled={restoreAccount.isPending && restoringId !== account.id}
                onClick={() => handleRestore(account)}
              />
            }
          />
        ))}
      </List>
    </div>
  )
}
