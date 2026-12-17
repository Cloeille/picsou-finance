import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'
import { WarningCircle } from '@phosphor-icons/react'
import { ErrorScreen } from './ErrorScreen'

export function ServerErrorPage() {
  const { t } = useTranslation()
  const [searchParams] = useSearchParams()
  // The status the API answered, kept for a bug report; the title says what it means. Only a
  // three-digit status is shown: the address is anyone's to write, and the page must not
  // repeat whatever text a crafted link puts in it.
  const raw = searchParams.get('code') ?? ''
  const code = /^\d{3}$/.test(raw) ? raw : '500'
  return (
    <ErrorScreen
      icon={WarningCircle}
      title={t('error.serverErrorTitle')}
      message={t('error.serverError')}
      detail={t('error.serverErrorCode', { code })}
    />
  )
}
