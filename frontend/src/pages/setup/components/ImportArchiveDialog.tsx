import { useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useQueryClient } from '@tanstack/react-query'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { FileInput } from '@astryxdesign/core/FileInput'
import { Icon } from '@astryxdesign/core/Icon'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { UploadSimple } from '@phosphor-icons/react'
import { FieldToggle, PasswordField } from '@/components/shared/AuthFields'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import type { ArchiveImportStatus } from '@/features/setup/api'
import {
  ARCHIVE_EXTENSION,
  ARCHIVE_MIN_PASSPHRASE_CHARS,
  archiveCodeKey,
  archiveUploadErrorKey,
  passphraseLength,
} from '@/features/setup/archive-import'
import { SETUP_STATUS_KEY, useArchiveImport } from '@/features/setup/hooks'

interface ImportArchiveDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** The desktop app relaunches its window to apply the archive; Docker restarts in-process. */
  desktop: boolean
  /** An import this page did not start (a reload during the restart, a failed import): shown as is. */
  reported?: ArchiveImportStatus
}

/**
 * Restores an encrypted archive from the first setup screen, on Docker and on desktop alike.
 * The server stages the archive and restarts to apply it, so the dialog follows the restart
 * (the server is unreachable for a while) until the new process reports `done` or `failed`.
 * The passphrase lives in this component's state only: it is never displayed back, stored or
 * put in a message.
 */
export function ImportArchiveDialog({ open, onOpenChange, desktop, reported }: ImportArchiveDialogProps) {
  const { t, i18n } = useTranslation()
  const navigate = useNavigate()
  const queryClient = useQueryClient()
  const { phase, start, resume, adopt, reset } = useArchiveImport()
  const fileInput = useRef<HTMLInputElement>(null)
  const [file, setFile] = useState<File | null>(null)
  const [passphrase, setPassphrase] = useState('')
  const [revealed, setRevealed] = useState(false)
  // Set by a press of Import: the file and the passphrase then say under themselves what is missing.
  const [submitted, setSubmitted] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const tooShort = passphraseLength(passphrase) < ARCHIVE_MIN_PASSPHRASE_CHARS
  const fileError = submitted && file === null ? t('setup.archive.fileRequired') : undefined
  const passphraseError = submitted && tooShort ? t('setup.archive.passphraseTooShort') : undefined
  const outcome = phase.name === 'finished' ? phase.outcome : null
  // Closing mid-upload or mid-restart would leave the user without the outcome; a finished
  // import only leaves through its own button, since the first screen is stale once imported.
  const locked = phase.name === 'uploading' || phase.name === 'restarting' || outcome?.state === 'done'

  // Primitives, so a refetch of the status that says the same thing does not adopt it again.
  const reportedState = reported?.state
  const reportedCode = reported?.state === 'failed' ? reported.code : ''
  useEffect(() => {
    if (!open) return
    if (reportedState === 'pending') adopt({ state: 'pending' })
    else if (reportedState === 'failed') adopt({ state: 'failed', code: reportedCode })
  }, [open, reportedState, reportedCode, adopt])

  const clearForm = () => {
    setFile(null)
    setPassphrase('')
    setRevealed(false)
    setSubmitted(false)
    setError(null)
    if (fileInput.current) fileInput.current.value = ''
  }

  const handleOpenChange = (next: boolean) => {
    if (!next && locked) return
    if (!next) {
      reset()
      clearForm()
    }
    onOpenChange(next)
  }
  const close = () => handleOpenChange(false)

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault()
    setSubmitted(true)
    if (!file || tooShort) {
      // The focus goes to the first field that says what is missing, once it has rendered.
      const form = e.currentTarget
      requestAnimationFrame(() => form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus())
      return
    }
    setError(null)
    try {
      await start(file, passphrase)
      setPassphrase('')
    } catch (err: unknown) {
      setError(t(archiveUploadErrorKey(err)))
    }
  }

  const retry = () => {
    reset()
    clearForm()
  }

  const goToLogin = () => {
    navigate('/login', { replace: true })
    // The restarted server holds the imported instance: what the wizard cached is stale.
    void queryClient.invalidateQueries({ queryKey: SETUP_STATUS_KEY })
  }

  // The focus goes back to the title each time the dialog moves to another stage.
  const step = outcome ? outcome.state : phase.name

  return (
    // `required` while locked: neither Escape nor a click beside the dialog closes it then.
    <Dialog isOpen={open} onOpenChange={handleOpenChange} width={480} padding={6} purpose={locked ? 'required' : 'form'}>
      {open && phase.name === 'idle' && (
        // `contents`: the form draws no box, so the layout keeps its header and footer in place.
        <form className="contents" noValidate onSubmit={handleSubmit}>
          <DialogLayout
            title={t('setup.archive.title')}
            subtitle={t('setup.archive.description')}
            onClose={close}
            step={step}
            error={error}
            footer={
              <DialogActions>
                <Button label={t('common.cancel')} variant="secondary" onClick={close} />
                <Button
                  type="submit"
                  label={t('setup.archive.submit')}
                  icon={<Icon icon={UploadSimple} />}
                  variant="primary"
                  isLoading={phase.name !== 'idle'}
                />
              </DialogActions>
            }
          >
            <ul className="flex list-disc flex-col gap-1.5 pl-5 text-sm leading-relaxed text-muted-foreground">
              <li>{t('setup.archive.willRestore')}</li>
              <li>{t('setup.archive.willSignIn')}</li>
              <li>{desktop ? t('setup.archive.willRestartDesktop') : t('setup.archive.willRestart')}</li>
            </ul>

            <FileInput
              ref={fileInput}
              label={t('setup.archive.fileLabel')}
              accept={ARCHIVE_EXTENSION}
              placeholder={t('setup.archive.chooseFile')}
              value={file}
              onChange={(chosen) => {
                setFile(Array.isArray(chosen) ? (chosen[0] ?? null) : chosen)
                setError(null)
              }}
              status={fileError ? { type: 'error', message: fileError } : undefined}
              width="100%"
            />

            <div className="flex flex-col gap-3">
              <PasswordField
                label={t('setup.archive.passphraseLabel')}
                description={t('setup.archive.passphraseHint')}
                value={passphrase}
                onChange={setPassphrase}
                autoComplete="off"
                revealed={revealed}
                error={passphraseError}
              />
              <FieldToggle
                label={revealed ? t('settings.archive.hidePassphrase') : t('settings.archive.showPassphrase')}
                onClick={() => setRevealed((shown) => !shown)}
              />
            </div>
          </DialogLayout>
        </form>
      )}

      {open && phase.name === 'uploading' && (
        <DialogLayout
          title={t('setup.archive.uploading.title')}
          subtitle={
            phase.progress >= 1
              ? t('setup.archive.uploading.verifying')
              : t('setup.archive.uploading.progress', { percent: Math.round(phase.progress * 100) })
          }
          step={step}
        >
          <ProgressBar
            label={t('setup.archive.uploading.title')}
            isLabelHidden
            value={Math.round(phase.progress * 100)}
            isIndeterminate={phase.progress >= 1}
          />
        </DialogLayout>
      )}

      {open && phase.name === 'restarting' && (
        <DialogLayout
          title={t('setup.archive.restarting.title')}
          subtitle={desktop ? t('setup.archive.restarting.bodyDesktop') : t('setup.archive.restarting.body')}
          step={step}
        >
          <div role="status" className="flex items-center gap-3">
            <Spinner size="sm" />
            <Text color="secondary">
              {phase.reachable ? t('setup.archive.restarting.applying') : t('setup.archive.restarting.waiting')}
            </Text>
          </div>
        </DialogLayout>
      )}

      {open && outcome?.state === 'done' && (
        <DialogLayout
          title={t('setup.archive.done.title')}
          subtitle={`${
            outcome.tables > 0
              ? t('setup.archive.done.summary', {
                  tables: outcome.tables.toLocaleString(i18n.language),
                  rows: outcome.rows.toLocaleString(i18n.language),
                })
              : t('setup.archive.done.restored')
          } ${t('setup.archive.done.next')}`}
          step={step}
          footer={
            <DialogActions>
              <Button label={t('setup.archive.done.cta')} variant="primary" onClick={goToLogin} />
            </DialogActions>
          }
        />
      )}

      {open && outcome?.state === 'failed' && (
        <DialogLayout
          title={t('setup.archive.failed.title')}
          subtitle={t('setup.archive.failed.untouched')}
          onClose={close}
          step={step}
          error={t(archiveCodeKey(outcome.code))}
          footer={
            <DialogActions>
              <Button label={t('common.close')} variant="secondary" onClick={close} />
              <Button label={t('common.retry')} variant="primary" onClick={retry} />
            </DialogActions>
          }
        />
      )}

      {open && outcome?.state === 'timeout' && (
        <DialogLayout
          title={t('setup.archive.timeout.title')}
          subtitle={desktop ? t('setup.archive.timeout.bodyDesktop') : t('setup.archive.timeout.body')}
          onClose={close}
          step={step}
          footer={
            <DialogActions>
              <Button label={t('setup.archive.timeout.cta')} variant="primary" onClick={() => void resume()} />
            </DialogActions>
          }
        />
      )}
    </Dialog>
  )
}
