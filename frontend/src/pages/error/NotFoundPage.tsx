import { useTranslation } from 'react-i18next'
import { FileDashed } from '@phosphor-icons/react'
import { ErrorScreen } from './ErrorScreen'

export function NotFoundPage() {
  const { t } = useTranslation()
  return <ErrorScreen icon={FileDashed} title={t('error.notFoundTitle')} message={t('error.notFound')} />
}
