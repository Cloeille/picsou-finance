import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { FileInput } from '@astryxdesign/core/FileInput'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { TextArea } from '@astryxdesign/core/TextArea'
import { Key } from '@phosphor-icons/react'
import { EnableBankingPublicKey } from '@/components/shared/EnableBankingPublicKey'
import { formatApiError } from '@/lib/errors'
import { useSetupFlowStore } from '@/stores/setup-flow-store'
import {
  useGenerateEnableBankingKeyPair,
  useImportEnableBankingPrivateKey,
} from '@/features/setup/hooks'
import { SetupHeader } from '../../components/SetupHeader'
import { EBStepActions, EBSubstepShell } from './EBSubstepShell'

interface Props {
  onNext: () => void
  onBack: () => void
}

/**
 * The application's key, worded as in Administration. The usual path is the file Enable Banking
 * downloaded when the application was made: choosing it imports it at once. Pasting it, or having
 * the server make a key whose public part goes to Enable Banking, is behind "Advanced".
 *
 * The draft keeps only the public part and how it came (imported or made here), never the private
 * key: a draft from before that distinction has no `keyPair` and asks for the key again.
 */
export function EBStep3Keypair({ onNext, onBack }: Props) {
  const { t } = useTranslation()
  const keyPair = useSetupFlowStore((s) => s.ebDraft.keyPair)
  const updateEbDraft = useSetupFlowStore((s) => s.updateEbDraft)
  const generate = useGenerateEnableBankingKeyPair()
  const importKey = useImportEnableBankingPrivateKey()

  const [file, setFile] = useState<File | null>(null)
  const [fileError, setFileError] = useState<string | null>(null)
  const [pasted, setPasted] = useState('')
  const [pasteError, setPasteError] = useState<string | null>(null)
  const [importing, setImporting] = useState<'file' | 'paste' | null>(null)
  const [triedWithoutKey, setTriedWithoutKey] = useState(false)
  const pending = generate.isPending || importKey.isPending

  async function importPem(privatePem: string, source: 'file' | 'paste') {
    setImporting(source)
    setTriedWithoutKey(false)
    try {
      const data = await importKey.mutateAsync({ privatePem })
      updateEbDraft({ keyPair: { mode: 'import', publicKeyPem: data.publicKeyPem } })
      return null
    } catch (err) {
      // The server's reason is about PKCS#8 parsing; what to do next is the useful part.
      return err
    } finally {
      setImporting(null)
    }
  }

  async function chooseFile(chosen: File | File[] | null) {
    const next = Array.isArray(chosen) ? (chosen[0] ?? null) : chosen
    setFile(next)
    setFileError(null)
    if (!next) return
    const err = await importPem((await next.text()).trim(), 'file')
    if (err === null) setFile(null)
    else setFileError(formatApiError(err, t, 'admin.enableBanking.key.importError'))
  }

  async function importPasted() {
    setPasteError(null)
    if (pasted.trim().length === 0) {
      setPasteError(t('admin.enableBanking.key.pasteError'))
      return
    }
    const err = await importPem(pasted.trim(), 'paste')
    if (err === null) setPasted('')
    else setPasteError(formatApiError(err, t, 'admin.enableBanking.key.pasteError'))
  }

  function makeKey() {
    setTriedWithoutKey(false)
    generate.mutate(undefined, {
      onSuccess: (data) => updateEbDraft({ keyPair: { mode: 'generate', publicKeyPem: data.publicKeyPem } }),
    })
  }

  function proceed() {
    if (!keyPair) {
      setTriedWithoutKey(true)
      return
    }
    onNext()
  }

  const fileStatus = fileError ?? (triedWithoutKey ? t('setup.enablebanking.keypair.required') : null)

  return (
    <EBSubstepShell current={4} total={5}>
      <SetupHeader title={t('admin.enableBanking.key.title')}>{t('admin.enableBanking.key.description')}</SetupHeader>

      {keyPair?.mode === 'import' && (
        <Banner
          status="success"
          role="status"
          title={t('admin.enableBanking.key.imported')}
          description={t('setup.enablebanking.keypair.importedDetail')}
        />
      )}

      <FileInput
        label={t('admin.enableBanking.key.file')}
        isLabelHidden
        mode="dropzone"
        accept=".pem,application/x-pem-file,text/plain"
        value={file}
        onChange={(chosen) => void chooseFile(chosen)}
        placeholder={t('admin.enableBanking.key.choose')}
        isLoading={importing === 'file'}
        status={fileStatus ? { type: 'error', message: fileStatus } : undefined}
      />

      {/* Open on the way back to a key made here, so its public part is still on screen. */}
      <Collapsible
        trigger={<Text weight="medium">{t('admin.enableBanking.key.advanced')}</Text>}
        defaultIsOpen={keyPair?.mode === 'generate'}
      >
        <div className="flex flex-col gap-5 pt-2">
          <div className="flex flex-col items-start gap-3">
            <div className="w-full">
              <TextArea
                label={t('admin.enableBanking.key.pasteLabel')}
                description={t('admin.enableBanking.key.pasteHint')}
                value={pasted}
                onChange={(value) => {
                  setPasted(value)
                  setPasteError(null)
                }}
                placeholder={'-----BEGIN PRIVATE KEY-----\n…\n-----END PRIVATE KEY-----'}
                rows={5}
                hasSpellCheck={false}
                status={pasteError ? { type: 'error', message: pasteError } : undefined}
                width="100%"
              />
            </div>
            <Button
              label={t('admin.enableBanking.key.pasteImport')}
              variant="secondary"
              size="sm"
              isLoading={importing === 'paste'}
              onClick={() => void importPasted()}
            />
          </div>

          <div className="flex flex-col items-start gap-3 border-t border-border pt-5">
            <div className="flex flex-col gap-1">
              <Text weight="medium">{t('admin.enableBanking.key.serverTitle')}</Text>
              <Text type="supporting" color="secondary">{t('admin.enableBanking.key.serverBody')}</Text>
            </div>
            {keyPair?.mode === 'generate' ? (
              <EnableBankingPublicKey pem={keyPair.publicKeyPem} />
            ) : (
              <Button
                label={t('admin.enableBanking.key.generate')}
                variant="secondary"
                size="sm"
                icon={<Icon icon={Key} />}
                isLoading={generate.isPending}
                onClick={makeKey}
              />
            )}
            {generate.isError && (
              <Banner
                status="error"
                role="alert"
                title={t('setup.enablebanking.keypair.error')}
                description={formatApiError(generate.error, t)}
              />
            )}
          </div>
        </div>
      </Collapsible>

      <EBStepActions>
        <Button label={t('setup.enablebanking.back')} variant="secondary" isDisabled={pending} onClick={onBack} />
        <Button
          label={t(keyPair?.mode === 'generate' ? 'setup.enablebanking.keypair.uploadedCta' : 'setup.enablebanking.continue')}
          variant="primary"
          isLoading={pending}
          onClick={proceed}
        />
      </EBStepActions>
    </EBSubstepShell>
  )
}
