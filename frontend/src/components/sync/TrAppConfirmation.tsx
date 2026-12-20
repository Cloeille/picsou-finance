import { useEffect, useState } from 'react'
import { DeviceMobile } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { Icon } from '@astryxdesign/core/Icon'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'

function formatCountdown(totalSeconds: number): string {
  const safe = Math.max(0, totalSeconds)
  return `${Math.floor(safe / 60)}:${String(safe % 60).padStart(2, '0')}`
}

interface TrAppConfirmationProps {
  /** Window the member has to confirm the login in the Trade Republic app. */
  countdownInSeconds: number
  className?: string
}

/**
 * Prompt shown while `auth/complete` stays open for the in-app confirmation. The countdown
 * starts when this mounts, i.e. right after `auth/initiate` answered.
 */
export function TrAppConfirmation({ countdownInSeconds, className }: TrAppConfirmationProps) {
  const { t } = useTranslation()
  const [deadline] = useState(() => Date.now() + countdownInSeconds * 1000)
  const [now, setNow] = useState(() => Date.now())

  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [])

  const remaining = Math.max(0, Math.ceil((deadline - now) / 1000))

  return (
    <div className={`flex items-start gap-3 ${className ?? ''}`} data-testid="tr-app-confirmation">
      <Icon icon={DeviceMobile} color="secondary" />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <Text>{t('sync.tr.appConfirmPrompt')}</Text>
        <Text type="supporting" color="secondary">
          {t('sync.tr.appConfirmHint')} {t('sync.tr.countdownLabel')}{' '}
          <Text weight="semibold" hasTabularNumbers data-testid="tr-countdown">
            {formatCountdown(remaining)}
          </Text>
        </Text>
      </div>
      <Spinner size="sm" />
    </div>
  )
}
