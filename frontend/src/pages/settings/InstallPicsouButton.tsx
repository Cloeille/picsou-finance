import { useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { DownloadSimple } from '@phosphor-icons/react'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog'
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

function InstallationGuide() {
  const { t } = useTranslation()
  const guide = installationGuide()
  const mobile = guide === 'ios' || guide === 'android'
  const description = window.isSecureContext ? (mobile ? 'mobile' : 'desktop') : 'https'

  return (
    <DialogContent size="sm">
      <DialogHeader className="flex-row items-center gap-3">
        <img src="/apple-touch-icon.png" alt="" className="size-12 shrink-0 rounded-xl" />
        <div className="min-w-0 space-y-1">
          <DialogTitle>{t('settings.install.action')}</DialogTitle>
          <DialogDescription>{t(`settings.install.${description}`)}</DialogDescription>
        </div>
      </DialogHeader>
      {window.isSecureContext && (
        <ol className="space-y-4">
          {[0, 1, 2].map((step) => (
            <li key={step} className="flex items-start gap-3">
              <span
                aria-hidden="true"
                className="flex size-6 shrink-0 items-center justify-center rounded-full bg-muted font-medium tabular-nums"
              >
                {step + 1}
              </span>
              <span className="min-w-0 [&_strong]:font-semibold">
                <Trans i18nKey={`settings.install.${guide}.${step}`} />
              </span>
            </li>
          ))}
        </ol>
      )}
      <DialogFooter>
        <DialogClose asChild>
          <Button type="button">{t('common.close')}</Button>
        </DialogClose>
      </DialogFooter>
    </DialogContent>
  )
}

export function InstallPicsouButton() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const prompting = useWebInstallStore((s) => s.offer === 'prompting')

  async function handleOpenChange(next: boolean) {
    if (!next) setOpen(false)
    else if (await requestWebInstall() === 'manual') setOpen(true)
  }

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogTrigger asChild>
        <Button type="button" variant="outline" className="w-full sm:w-auto" disabled={prompting}>
          <DownloadSimple aria-hidden="true" />
          {t('settings.install.action')}
        </Button>
      </DialogTrigger>
      <InstallationGuide />
    </Dialog>
  )
}
