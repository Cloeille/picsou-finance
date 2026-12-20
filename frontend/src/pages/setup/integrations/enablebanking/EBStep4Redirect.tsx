import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Link } from '@astryxdesign/core/Link'
import { Text } from '@astryxdesign/core/Text'
import { CopyValue } from '@/components/shared/CopyValue'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { useAppStore } from '@/stores/app-store'
import {
  defaultEnableBankingRedirectUri,
  isDesktopEnableBankingMode,
} from '@/features/desktop/enable-banking'
import { SetupHeader } from '../../components/SetupHeader'
import { EBStepActions, EBSubstepShell } from './EBSubstepShell'

const REPOSITORY = 'https://github.com/Cloeille/picsou-finance/blob/main'

interface Props {
  onNext: () => void
  onBack: () => void
}

/**
 * Registering the application comes before its ID, which Enable Banking only shows once the
 * application exists: the return address to paste, the fields of its form, then the activation
 * that lets it read the person's own accounts.
 */
export function EBStep4Redirect({ onNext, onBack }: Props) {
  const { t } = useTranslation()
  const draft = useSetupFlowStore((s) => s.ebDraft)
  const desktopMode = isDesktopEnableBankingMode(useAppStore((s) => s.desktopMode))
  const redirectUri = draft.redirectUri || defaultEnableBankingRedirectUri(desktopMode)

  return (
    <EBSubstepShell current={2} total={5}>
      <SetupHeader title={t('setup.enablebanking.redirect.title')}>{t('setup.enablebanking.redirect.body')}</SetupHeader>

      <div className="flex flex-col gap-2">
        <Text weight="medium">{t('setup.enablebanking.redirect.uriLabel')}</Text>
        <CopyValue value={redirectUri} copyLabel={t('setup.enablebanking.redirect.copy')} />
        {desktopMode && <Text type="supporting" color="secondary">{t('setup.enablebanking.redirect.desktopNote')}</Text>}
      </div>

      <Card padding={4}>
        <div className="flex flex-col gap-3">
          <h2 className="text-base font-semibold">{t('setup.enablebanking.redirect.checklistTitle')}</h2>
          <ul className="flex list-disc flex-col gap-2 pl-5 text-sm text-muted-foreground">
            <li>{t('setup.enablebanking.redirect.environment')}</li>
            <li>{t('setup.enablebanking.redirect.name')}</li>
            <li>{t('setup.enablebanking.redirect.description')}</li>
            <li>{t('setup.enablebanking.redirect.email')}</li>
            <li>
              {t('setup.enablebanking.redirect.policyUrls')}
              <span className="mt-1 flex flex-wrap gap-x-4 gap-y-1">
                <Link href={`${REPOSITORY}/SECURITY.md`} isExternalLink type="supporting">SECURITY.md</Link>
                <Link href={`${REPOSITORY}/LICENSE`} isExternalLink type="supporting">LICENSE</Link>
              </span>
            </li>
            <li>{t('setup.enablebanking.redirect.keyMethod')}</li>
          </ul>
        </div>
      </Card>

      <Banner
        status="info"
        title={t('setup.enablebanking.redirect.activationTitle')}
        description={
          <span className="flex flex-col gap-2">
            <span>{t('setup.enablebanking.redirect.activationBody')}</span>
            <span>{t('setup.enablebanking.redirect.restrictedMode')}</span>
          </span>
        }
      />

      <EBStepActions>
        <Button label={t('setup.enablebanking.back')} variant="secondary" onClick={onBack} />
        <Button label={t('setup.enablebanking.redirect.addedCta')} variant="primary" onClick={onNext} />
      </EBStepActions>
    </EBSubstepShell>
  )
}
