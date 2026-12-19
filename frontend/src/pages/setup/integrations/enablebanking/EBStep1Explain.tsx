import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { ArrowSquareOut } from '@phosphor-icons/react'
import { EnableBankingLogo } from '../../components/IntegrationLogos'
import { SetupHeader } from '../../components/SetupHeader'
import { EBSubstepShell } from './EBSubstepShell'

// Enable Banking makes the account on the first sign-in, from an emailed one-time link.
const ENABLE_BANKING_SIGN_IN = 'https://enablebanking.com/sign-in/'

export function EBStep1Explain({ onNext }: { onNext: () => void }) {
  const { t } = useTranslation()
  const [signupOpened, setSignupOpened] = useState(false)

  const openSignup = () => {
    window.open(ENABLE_BANKING_SIGN_IN, '_blank', 'noopener,noreferrer')
    setSignupOpened(true)
  }

  return (
    <EBSubstepShell current={1} total={5}>
      <div className="flex flex-col items-center gap-4">
        <EnableBankingLogo className="size-9" />
        <SetupHeader title={t('setup.enablebanking.explain.title')}>{t('admin.enableBanking.description')}</SetupHeader>
      </div>

      <Collapsible trigger={<Text weight="medium">{t('setup.enablebanking.explain.psd2Popover')}</Text>} defaultIsOpen={false}>
        <div className="pt-2">
          <Text color="secondary">{t('setup.enablebanking.explain.psd2Body')}</Text>
        </div>
      </Collapsible>

      <Banner
        status="warning"
        title={t('setup.enablebanking.explain.prodWarningTitle')}
        description={t('setup.enablebanking.explain.prodWarningBody')}
      />
      <Text type="supporting" color="secondary">{t('setup.enablebanking.explain.psd2ScopeNote')}</Text>

      {signupOpened ? (
        <>
          <Banner
            status="info"
            role="status"
            title={t('setup.enablebanking.explain.signupOpened')}
            description={t('setup.enablebanking.explain.magicLinkHint')}
          />
          <Button label={t('setup.enablebanking.explain.continueAfterSignup')} variant="primary" onClick={onNext} className="w-full" />
        </>
      ) : (
        <div className="flex flex-col gap-3">
          <Button label={t('setup.enablebanking.explain.haveAccount')} variant="primary" onClick={onNext} className="w-full" />
          <Button
            label={t('setup.enablebanking.explain.needAccount')}
            variant="secondary"
            icon={<Icon icon={ArrowSquareOut} />}
            onClick={openSignup}
            className="w-full"
          />
        </div>
      )}
    </EBSubstepShell>
  )
}
