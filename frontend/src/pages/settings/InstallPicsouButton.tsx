import { useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { DownloadSimple } from '@phosphor-icons/react'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { requestWebInstall, useWebInstallStore } from '@/stores/web-install-store'

// The browser decides whether to offer a prompt. Device hints only select manual instructions.
function installationGuide() {
  const { userAgent, maxTouchPoints } = navigator
  // iPadOS can request desktop sites with a Macintosh user agent.
  if (/iPhone|iPad|iPod/.test(userAgent) || (/Macintosh/.test(userAgent) && maxTouchPoints > 1)) return 'ios'
  if (/Android/.test(userAgent)) return 'android'
  if (/Edg\//.test(userAgent)) return 'edge'
  if (/Chrome\//.test(userAgent)) return 'chrome'
  if (/Windows/.test(userAgent)) return 'edge'
  if (/Macintosh/.test(userAgent)) return 'mac'
  return 'chrome'
}

/**
 * How to install Picsou from this browser, in three numbered steps. Over plain HTTP no browser
 * installs a web app, so the dialog says that instead of steps that would not work.
 */
function InstallationGuide({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation()
  const guide = installationGuide()
  const mobile = guide === 'ios' || guide === 'android'
  const description = window.isSecureContext ? (mobile ? 'mobile' : 'desktop') : 'https'

  return (
    <DialogLayout
      title={t('settings.install.action')}
      subtitle={t(`settings.install.${description}`)}
      onClose={onClose}
      footer={
        <DialogActions>
          <Button label={t('common.close')} variant="primary" onClick={onClose} />
        </DialogActions>
      }
    >
      {window.isSecureContext && (
        <ol className="flex flex-col gap-4">
          {[0, 1, 2].map((step) => (
            <li key={step} className="flex items-start gap-3">
              <span
                aria-hidden="true"
                className="flex size-6 shrink-0 items-center justify-center rounded-full bg-[var(--color-background-muted)] text-sm font-medium tabular-nums"
              >
                {step + 1}
              </span>
              <Text className="min-w-0 pt-0.5 [&_strong]:font-semibold">
                <Trans i18nKey={`settings.install.${guide}.${step}`} />
              </Text>
            </li>
          ))}
        </ol>
      )}
    </DialogLayout>
  )
}

export function InstallPicsouButton() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const prompting = useWebInstallStore((s) => s.offer === 'prompting')

  // The browser's own prompt comes first when it offers one; the steps only when it does not.
  async function install() {
    if (await requestWebInstall() === 'manual') setOpen(true)
  }

  return (
    <>
      <Button
        label={t('settings.install.action')}
        variant="secondary"
        icon={<Icon icon={DownloadSimple} />}
        isLoading={prompting}
        onClick={() => void install()}
        className="w-full sm:w-auto"
      />
      <Dialog isOpen={open} onOpenChange={setOpen} width={480} padding={6} purpose="info">
        {open && <InstallationGuide onClose={() => setOpen(false)} />}
      </Dialog>
    </>
  )
}
