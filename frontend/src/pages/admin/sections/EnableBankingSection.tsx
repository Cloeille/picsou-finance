import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { CodeBlock } from '@astryxdesign/core/CodeBlock'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { FileInput } from '@astryxdesign/core/FileInput'
import { Icon } from '@astryxdesign/core/Icon'
import { Link } from '@astryxdesign/core/Link'
import { Step, Stepper } from '@astryxdesign/core/Stepper'
import { Text } from '@astryxdesign/core/Text'
import { TextArea } from '@astryxdesign/core/TextArea'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Check, Copy, DownloadSimple, Key } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import type { AdminEnableBankingSettings } from '@/features/admin/api'
import {
  useGenerateEnableBankingKeyPair,
  useImportEnableBankingPrivateKey,
  useUpdateEnableBanking,
} from '@/features/admin/hooks'
import {
  DESKTOP_ENABLE_BANKING_REDIRECT_URI,
  isDesktopEnableBankingMode,
} from '@/features/desktop/enable-banking'
import { extractErrorMessage } from '@/lib/errors'
import { useAppStore } from '@/stores/app-store'

// Where an administrator signs in to Enable Banking; the first-run wizard opens the same page.
const ENABLE_BANKING_SIGN_IN = 'https://enablebanking.com/sign-in/'

const isHttpUrl = (value: string) => {
  try {
    const url = new URL(value)
    return url.protocol === 'https:' || url.protocol === 'http:'
  } catch {
    return false
  }
}

/**
 * Administration → Banks and integrations: Enable Banking, set up in two steps that each save on
 * their own. The application (its ID and the return address the bank sends people back to), then
 * the application's key. The steps read the stored settings, not the fields being edited, so a
 * check means the server has it.
 */
export function EnableBankingSection({ settings }: { settings: AdminEnableBankingSettings }) {
  const { t } = useTranslation()
  const appDone = settings.applicationId.length > 0 && settings.redirectUri.length > 0
  const keyDone = settings.privateKeyPresent
  // Past the last step once both are stored, so both show as done.
  const activeStep = !appDone ? 0 : !keyDone ? 1 : 2

  return (
    <Card padding={5}>
      <CardHeader title={t('admin.enableBanking.title')} hint={t('admin.enableBanking.description')} />
      <div className="flex flex-col gap-5">
        {appDone && keyDone ? (
          <Banner status="success" title={t('admin.enableBanking.ready')} description={t('admin.enableBanking.readyDetail')} />
        ) : (
          <Banner status="warning" title={t('admin.enableBanking.incomplete')} description={t('admin.enableBanking.incompleteDetail')} />
        )}

        <Stepper orientation="vertical" activeStep={activeStep} label={t('admin.enableBanking.stepsLabel')}>
          <Step step={0} label={t('admin.enableBanking.app.title')}>
            <ApplicationStep settings={settings} />
          </Step>
          <Step step={1} label={t('admin.enableBanking.key.title')}>
            <KeyStep present={keyDone} />
          </Step>
        </Stepper>

        <Text type="supporting" color="secondary">{t('admin.enableBanking.restrictedModeNote')}</Text>
      </div>
    </Card>
  )
}

interface ApplicationValues {
  applicationId: string
  redirectUri: string
}

const sameValues = (a: ApplicationValues, b: ApplicationValues) =>
  a.applicationId === b.applicationId && a.redirectUri === b.redirectUri

function ApplicationStep({ settings }: { settings: AdminEnableBankingSettings }) {
  const { t } = useTranslation()
  const update = useUpdateEnableBanking()
  const desktopMode = isDesktopEnableBankingMode(useAppStore((s) => s.desktopMode))

  const stored = { applicationId: settings.applicationId, redirectUri: settings.redirectUri }
  // What the server holds, against which the fields are dirty.
  const [saved, setSaved] = useState(stored)
  const [values, setValues] = useState(stored)
  const [triedInvalid, setTriedInvalid] = useState(false)
  const dirty = !sameValues(values, saved)

  // A refetch (the key step's save, another tab) is taken in only while nothing is being edited,
  // and only when it says something new: the fields keep their focus otherwise.
  const [lastStored, setLastStored] = useState(stored)
  if (!sameValues(stored, lastStored)) {
    setLastStored(stored)
    if (!dirty) {
      setSaved(stored)
      setValues(stored)
    }
  }

  const applicationId = values.applicationId.trim()
  const redirectUri = values.redirectUri.trim()
  const idInvalid = triedInvalid && applicationId.length === 0
  const uriInvalid = triedInvalid && !isHttpUrl(redirectUri)

  function submit(event: React.FormEvent) {
    event.preventDefault()
    if (applicationId.length === 0 || !isHttpUrl(redirectUri)) {
      setTriedInvalid(true)
      return
    }
    setTriedInvalid(false)
    const payload = { applicationId, redirectUri }
    update.mutate(payload, {
      onSuccess: () => {
        setSaved(payload)
        setValues(payload)
        toast.success(t('admin.enableBanking.app.saved'))
      },
    })
  }

  // Pasted IDs and addresses: no capitals, corrections or spell-check underlines.
  const plainEntry = { autoCapitalize: 'none', spellCheck: false, autoComplete: 'off' } as Record<string, unknown>

  return (
    <form onSubmit={submit} className="flex flex-col gap-4 pt-1 pb-2" noValidate>
      <div className="flex flex-col items-start gap-2">
        <Text type="supporting" color="secondary">{t('admin.enableBanking.app.description')}</Text>
        <Link href={ENABLE_BANKING_SIGN_IN} isExternalLink type="supporting">
          {t('admin.enableBanking.app.open')}
        </Link>
      </div>
      <div className="sm:max-w-md">
        <TextInput
          label={t('admin.enableBanking.app.applicationId')}
          description={t('admin.enableBanking.app.applicationIdHint')}
          value={values.applicationId}
          onChange={(applicationId) => setValues((prev) => ({ ...prev, applicationId }))}
          status={idInvalid ? { type: 'error', message: t('admin.enableBanking.app.applicationIdRequired') } : undefined}
          width="100%"
          {...plainEntry}
        />
      </div>
      <div className="sm:max-w-md">
        <TextInput
          label={t('admin.enableBanking.app.redirectUri')}
          // On the desktop app the address is fixed and never loads: the window catches it.
          description={t(desktopMode ? 'setup.enablebanking.redirect.desktopNote' : 'admin.enableBanking.app.redirectUriHint')}
          placeholder={desktopMode ? DESKTOP_ENABLE_BANKING_REDIRECT_URI : 'https://picsou.example.com/sync/callback'}
          value={values.redirectUri}
          onChange={(redirectUri) => setValues((prev) => ({ ...prev, redirectUri }))}
          status={uriInvalid ? { type: 'error', message: t('admin.enableBanking.app.redirectUriInvalid') } : undefined}
          width="100%"
          {...plainEntry}
          {...({ inputMode: 'url' } as Record<string, unknown>)}
        />
      </div>
      {update.error && (
        <Banner status="error" title={t('common.error')} description={extractErrorMessage(update.error)} role="alert" />
      )}
      <div className="flex justify-end">
        <Button type="submit" variant="primary" label={t('common.save')} isLoading={update.isPending} isDisabled={!dirty} />
      </div>
    </form>
  )
}

/**
 * The application's key. The usual path is the file Enable Banking downloaded when the
 * application was created: choosing it imports it at once. Pasting it, or letting the server make
 * a key whose public part goes to Enable Banking, is behind "Advanced". Making a key returns the
 * stored one's public part when there is one, so it never breaks a key already registered.
 */
function KeyStep({ present }: { present: boolean }) {
  const { t } = useTranslation()
  const importKey = useImportEnableBankingPrivateKey()
  const generate = useGenerateEnableBankingKeyPair()

  const [file, setFile] = useState<File | null>(null)
  const [fileError, setFileError] = useState<string | null>(null)
  const [pasted, setPasted] = useState('')
  const [pasteError, setPasteError] = useState<string | null>(null)
  const [publicPem, setPublicPem] = useState<string | null>(null)
  const [importing, setImporting] = useState<'file' | 'paste' | null>(null)

  async function importPem(pem: string, source: 'file' | 'paste') {
    setImporting(source)
    try {
      await importKey.mutateAsync(pem)
      // A public part shown for an earlier server key no longer matches the stored key.
      setPublicPem(null)
      toast.success(t('admin.enableBanking.key.imported'))
      return true
    } catch {
      // The server's reason is about PKCS#8 parsing; what to do next is the useful part.
      return false
    } finally {
      setImporting(null)
    }
  }

  async function chooseFile(chosen: File | File[] | null) {
    const next = Array.isArray(chosen) ? (chosen[0] ?? null) : chosen
    setFile(next)
    setFileError(null)
    if (!next) return
    const ok = await importPem((await next.text()).trim(), 'file')
    if (ok) setFile(null)
    else setFileError(t('admin.enableBanking.key.importError'))
  }

  async function importPasted() {
    setPasteError(null)
    const ok = await importPem(pasted.trim(), 'paste')
    if (ok) setPasted('')
    else setPasteError(t('admin.enableBanking.key.pasteError'))
  }

  return (
    <div className="flex flex-col gap-4 pt-1 pb-2">
      <Text type="supporting" color="secondary">{t('admin.enableBanking.key.description')}</Text>
      {present && <Text type="supporting">{t('admin.enableBanking.key.present')}</Text>}
      <FileInput
        label={t('admin.enableBanking.key.file')}
        isLabelHidden
        mode="dropzone"
        accept=".pem,application/x-pem-file,text/plain"
        value={file}
        onChange={(chosen) => void chooseFile(chosen)}
        placeholder={t('admin.enableBanking.key.choose')}
        isLoading={importing === 'file'}
        status={fileError ? { type: 'error', message: fileError } : undefined}
      />

      <Collapsible trigger={<Text weight="medium">{t('admin.enableBanking.key.advanced')}</Text>} defaultIsOpen={false}>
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
              type="button"
              variant="secondary"
              size="sm"
              className="picsou-touch-hit"
              label={t('admin.enableBanking.key.pasteImport')}
              isLoading={importing === 'paste'}
              isDisabled={pasted.trim().length === 0}
              onClick={() => void importPasted()}
            />
          </div>

          <div className="flex flex-col items-start gap-3 border-t border-border pt-5">
            <div className="flex flex-col gap-1">
              <Text weight="medium">{t('admin.enableBanking.key.serverTitle')}</Text>
              <Text type="supporting" color="secondary">{t('admin.enableBanking.key.serverBody')}</Text>
            </div>
            {!publicPem && (
              <Button
                type="button"
                variant="secondary"
                size="sm"
                icon={<Icon icon={Key} />}
                className="picsou-touch-hit"
                label={t(present ? 'admin.enableBanking.key.showPublic' : 'admin.enableBanking.key.generate')}
                isLoading={generate.isPending}
                onClick={() => generate.mutate(undefined, { onSuccess: (data) => setPublicPem(data.publicKeyPem) })}
              />
            )}
            {generate.error && (
              <Banner status="error" title={t('common.error')} description={extractErrorMessage(generate.error)} role="alert" />
            )}
            {publicPem && <PublicKey pem={publicPem} />}
          </div>
        </div>
      </Collapsible>
    </div>
  )
}

function PublicKey({ pem }: { pem: string }) {
  const { t } = useTranslation()
  const [copied, setCopied] = useState(false)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  useEffect(() => () => { if (timer.current) clearTimeout(timer.current) }, [])

  async function copy() {
    try {
      await navigator.clipboard.writeText(pem)
      setCopied(true)
      if (timer.current) clearTimeout(timer.current)
      timer.current = setTimeout(() => setCopied(false), 1500)
    } catch {
      // No clipboard over plain HTTP: the block stays on screen to select, or to download.
    }
  }

  function download() {
    const url = URL.createObjectURL(new Blob([pem], { type: 'application/x-pem-file' }))
    const a = document.createElement('a')
    a.href = url
    a.download = 'picsou-enablebanking-public.pem'
    document.body.appendChild(a)
    a.click()
    a.remove()
    URL.revokeObjectURL(url)
  }

  return (
    <div className="flex w-full min-w-0 flex-col gap-3">
      <Text type="supporting" color="secondary">{t('admin.enableBanking.key.uploadInstruction')}</Text>
      <CodeBlock
        code={pem}
        hasLanguageLabel={false}
        hasCopyButton={false}
        isWrapped
        size="sm"
        width="100%"
      />
      <div className="flex flex-col gap-2 sm:flex-row">
        <Button
          type="button"
          variant="secondary"
          size="sm"
          icon={<Icon icon={copied ? Check : Copy} />}
          className="picsou-touch-hit"
          label={copied ? t('common.copied') : t('admin.enableBanking.key.copy')}
          onClick={() => void copy()}
        />
        <Button
          type="button"
          variant="secondary"
          size="sm"
          icon={<Icon icon={DownloadSimple} />}
          className="picsou-touch-hit"
          label={t('admin.enableBanking.key.download')}
          onClick={download}
        />
      </div>
    </div>
  )
}
