import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { Key } from '@phosphor-icons/react'
import type { SetupSsoInfo } from '@/features/setup/api'
import { submitSsoStart } from '@/features/sso/start'

/** The admin step when the first admin must come from the SSO admin group. */
export function SetupAdminSso({ sso }: { sso: SetupSsoInfo }) {
  const { t } = useTranslation()

  if (!sso.enabled) {
    return <Banner role="alert" status="error" title={t('setup.admin.ssoMisconfigured')} />
  }
  return (
    <div className="flex flex-col gap-4 text-center">
      <Text color="secondary">{t('setup.admin.ssoHint', { provider: sso.providerName })}</Text>
      <Button
        label={t('setup.admin.ssoContinue', { provider: sso.providerName })}
        variant="primary"
        icon={<Icon icon={Key} />}
        onClick={() => submitSsoStart({ intent: 'setup' })}
        className="w-full"
      />
    </div>
  )
}
