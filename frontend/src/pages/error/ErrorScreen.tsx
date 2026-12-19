import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Button } from '@astryxdesign/core/Button'
import { EmptyState } from '@astryxdesign/core/EmptyState'
import { Icon } from '@astryxdesign/core/Icon'
import { ArrowLeft, type Icon as PhosphorIcon } from '@phosphor-icons/react'

function hasInAppHistory(): boolean {
  if (typeof window === 'undefined') return false
  const state = window.history.state as { idx?: unknown } | null
  return typeof state?.idx === 'number' && state.idx > 0
}

/**
 * A page that cannot be shown: what happened in words, then the way out. Back appears only when
 * this tab came from another page of the app; the home page is always offered.
 */
export function ErrorScreen({
  icon,
  title,
  message,
  detail,
}: {
  icon: PhosphorIcon
  title: string
  message: string
  /** A line for whoever the member reports the problem to, such as the error's code. */
  detail?: string
}) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const canGoBack = hasInAppHistory()
  return (
    <div className="flex flex-1 items-center justify-center p-2">
      <EmptyState
        icon={<Icon icon={icon} />}
        title={title}
        headingLevel={1}
        description={detail ? `${message} ${detail}` : message}
        actions={
          <div className="flex flex-wrap justify-center gap-2">
            {canGoBack && (
              <Button
                label={t('common.back')}
                variant="secondary"
                icon={<Icon icon={ArrowLeft} />}
                onClick={() => navigate(-1)}
              />
            )}
            <Button label={t('error.backToDashboard')} variant="primary" href="/" />
          </div>
        }
      />
    </div>
  )
}
