import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Text } from '@astryxdesign/core/Text'

/**
 * One line above figures kept from an earlier read, when reading them again failed. `ErrorState`
 * is for a block with nothing to show. The button stays busy while the read it started runs: a
 * second click would cancel it and start over, on a server that is already slow.
 */
export function RefreshFailed({ onRetry }: { onRetry: () => unknown }) {
  const { t } = useTranslation()
  const [retrying, setRetrying] = useState(false)
  const retry = async () => {
    setRetrying(true)
    try {
      await onRetry()
    } finally {
      setRetrying(false)
    }
  }
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
      <Text color="secondary">{t('common.refreshFailed')}</Text>
      <Button
        label={t('common.retry')}
        variant="secondary"
        size="sm"
        isLoading={retrying}
        onClick={() => void retry()}
      />
    </div>
  )
}
