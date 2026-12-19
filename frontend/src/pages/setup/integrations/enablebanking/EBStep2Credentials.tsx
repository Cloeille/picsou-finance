import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { TextInput } from '@astryxdesign/core/TextInput'
import { enableBankingConfigSchema } from '@/features/setup/schemas'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import { useAppStore } from '@/stores/app-store'
import { useWriteEnableBankingConfig } from '@/features/setup/hooks'
import { defaultEnableBankingRedirectUri } from '@/features/desktop/enable-banking'
import { formatApiError } from '@/lib/errors'
import { SetupHeader } from '../../components/SetupHeader'
import { EBStepActions, EBSubstepShell } from './EBSubstepShell'

interface Props {
  onNext: () => void
  onBack: () => void
}

/**
 * The application's ID, the one value to type. Enable Banking signs with the ID as the key ID, so
 * the server derives the rest; the return address comes from the previous step. Nothing is said
 * about a field until the first try to go on, and the button always answers.
 */
export function EBStep2Credentials({ onNext, onBack }: Props) {
  const { t } = useTranslation()
  const draft = useSetupFlowStore((s) => s.ebDraft)
  const updateEbDraft = useSetupFlowStore((s) => s.updateEbDraft)
  const desktopMode = useAppStore((s) => s.desktopMode)
  const writeConfig = useWriteEnableBankingConfig()
  const formRef = useRef<HTMLFormElement>(null)

  const [applicationId, setApplicationId] = useState(draft.applicationId ?? '')
  const [prodAcknowledged, setProdAcknowledged] = useState(false)
  const [submitted, setSubmitted] = useState(false)
  const [serverError, setServerError] = useState<string | null>(null)

  const defaultRedirect = defaultEnableBankingRedirectUri(desktopMode)
  const redirectUri = draft.redirectUri || defaultRedirect

  // Keep the address in the draft so the previous step shows the same one on the way back.
  useEffect(() => {
    if (!draft.redirectUri && defaultRedirect) updateEbDraft({ redirectUri: defaultRedirect })
  }, [draft.redirectUri, defaultRedirect, updateEbDraft])

  // A pasted ID often carries a space or a line break from the Control Panel: trimmed before the check.
  const parsed = enableBankingConfigSchema.safeParse({ applicationId: applicationId.trim(), redirectUri })
  const idError = parsed.success
    ? null
    : parsed.error.issues.find((issue) => issue.path[0] === 'applicationId')?.message ?? null
  const showIdError = submitted && idError !== null
  // Empty says what to do; a wrong shape says what shape, so the two read differently.
  const idMessage = applicationId.trim().length === 0
    ? t('admin.enableBanking.app.applicationIdRequired')
    : t(idError ?? 'setup.enablebanking.appIdFormat')
  // The address is not typed here but taken from this page's own; a page opened from a file or an
  // app scheme cannot make one, and nothing on this step could fix it, so it says where to go.
  const redirectInvalid = !parsed.success && parsed.error.issues.some((issue) => issue.path[0] === 'redirectUri')
  const showAckError = submitted && !prodAcknowledged

  async function submit(event: React.FormEvent) {
    event.preventDefault()
    setSubmitted(true)
    setServerError(null)
    if (!parsed.success || !prodAcknowledged) {
      // The first field that says what is missing takes the focus, as on every setup form.
      requestAnimationFrame(() => formRef.current?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus())
      return
    }
    const values = { applicationId: applicationId.trim(), redirectUri }
    updateEbDraft(values)
    try {
      await writeConfig.mutateAsync(values)
      onNext()
    } catch (err) {
      setServerError(formatApiError(err, t))
    }
  }

  return (
    <EBSubstepShell current={3} total={5}>
      <SetupHeader title={t('setup.enablebanking.creds.title')}>{t('setup.enablebanking.creds.body')}</SetupHeader>
      <form ref={formRef} onSubmit={(event) => void submit(event)} noValidate className="flex flex-col gap-6">
        <TextInput
          label={t('admin.enableBanking.app.applicationId')}
          description={t('admin.enableBanking.app.applicationIdHint')}
          placeholder="00000000-0000-0000-0000-000000000000"
          value={applicationId}
          onChange={setApplicationId}
          status={showIdError ? { type: 'error', message: idMessage } : undefined}
          autoCapitalize="none"
          hasAutoCorrect={false}
          hasSpellCheck={false}
          width="100%"
        />
        <CheckboxInput
          label={t('setup.enablebanking.creds.prodAcknowledge')}
          value={prodAcknowledged}
          onChange={setProdAcknowledged}
          status={showAckError ? { type: 'error', message: t('setup.enablebanking.creds.prodAcknowledgeRequired') } : undefined}
        />
        {submitted && redirectInvalid && (
          <Banner
            status="error"
            role="alert"
            title={t('setup.enablebanking.redirectInvalid')}
            description={t('setup.enablebanking.redirectFormat')}
          />
        )}
        {serverError && (
          <Banner status="error" role="alert" title={t('setup.enablebanking.creds.saveFailed')} description={serverError} />
        )}
        <EBStepActions>
          <Button label={t('setup.enablebanking.back')} variant="secondary" onClick={onBack} />
          <Button type="submit" label={t('setup.enablebanking.continue')} variant="primary" isLoading={writeConfig.isPending} />
        </EBStepActions>
      </form>
    </EBSubstepShell>
  )
}
