import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Key, ShieldCheck, ShieldSlash } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { useMfaStatus } from '@/features/mfa/hooks'
import { ssoErrorMessage } from '@/features/sso/errors'
import { useSignInMethods } from '@/features/sso/hooks'
import { useAppStore } from '@/stores/app-store'
import { ActionRow } from './ActionRow'
import { MfaDisableDialog } from './MfaDisableDialog'
import { MfaEnrollDialog } from './MfaEnrollDialog'
import type { CredentialAction } from './ReauthPanel'
import { RecoveryCodesDialog } from './RecoveryCodesDialog'
import { RemovePasswordDialog } from './RemovePasswordDialog'
import { SessionsList } from './SessionsList'
import { SetPasswordDialog } from './SetPasswordDialog'
import { useReturnArrival } from './settings-return'
import { LinkIdentityDialog, SignInMethodsCard } from './SignInMethodsCard'
import { UnlinkIdentityDialog } from './UnlinkIdentityDialog'

/** The actions Security resumes after an IdP re-authentication; the exports resume in Space and system. */
function parseSecurityResume(value: string | null): CredentialAction | null {
  switch (value) {
    case 'remove-password':
    case 'set-password':
    case 'link':
      return value
  }
  const unlink = /^unlink-([1-9]\d*)$/.exec(value ?? '')
  return unlink ? `unlink-${Number(unlink[1])}` : null
}

interface OpenDialog {
  action: CredentialAction
  /** Reopened on the way back from the IdP re-authentication, so already confirmed. */
  resumed: boolean
}

/**
 * Security: how the member signs in, the two-factor authentication of a password account, and
 * the devices that stay signed in, one card each. The data export moved to Space and system.
 */
export function SecuritySection() {
  const { t } = useTranslation()
  const arrival = useReturnArrival(parseSecurityResume)
  const [dialog, setDialog] = useState<OpenDialog | null>(() =>
    arrival.kind === 'resume' ? { action: arrival.action, resumed: true } : null,
  )
  const { data: status } = useMfaStatus()
  const { data: methods } = useSignInMethods()
  const sectionRef = useRef<HTMLDivElement>(null)

  // The outcome of the round trip may sit below the fold on a phone: bring it into view.
  useEffect(() => {
    if (arrival.kind === 'ssoError' || arrival.kind === 'linked') {
      sectionRef.current?.scrollIntoView({ block: 'start' })
    }
  }, [arrival])

  const openDialog = (action: CredentialAction) => setDialog({ action, resumed: false })
  const closeDialog = (open: boolean) => {
    if (!open) setDialog(null)
  }
  const resumedFor = (action: CredentialAction) => dialog?.action === action && dialog.resumed
  const unlinkTarget = methods?.identities.find(identity => dialog?.action === `unlink-${identity.id}`) ?? null

  return (
    <div ref={sectionRef} className="flex flex-col gap-6">
      {arrival.kind === 'ssoError' && <Banner status="error" title={ssoErrorMessage(t, arrival.code)} role="alert" />}
      {arrival.kind === 'linked' && <Banner status="success" title={t('settings.signInMethods.linked')} role="status" />}

      <SignInMethodsCard onAction={openDialog} />

      {/* Picsou's own code only guards the password: an account without one has nothing to protect. */}
      {methods?.hasPassword && <TwoFactorCard />}

      <Card padding={5}>
        <CardHeader title={t('settings.sessions')} hint={t('settings.sessionsDescription')} />
        <SessionsList />
      </Card>

      {methods && (
        <>
          <RemovePasswordDialog
            open={dialog?.action === 'remove-password'}
            onOpenChange={closeDialog}
            resumed={resumedFor('remove-password')}
            providerName={methods.providerName}
          />
          <SetPasswordDialog
            open={dialog?.action === 'set-password'}
            onOpenChange={closeDialog}
            resumed={resumedFor('set-password')}
            providerName={methods.providerName}
          />
          <UnlinkIdentityDialog
            identity={unlinkTarget}
            onOpenChange={closeDialog}
            resumed={unlinkTarget !== null && resumedFor(`unlink-${unlinkTarget.id}`)}
            providerName={methods.providerName}
          />
          <LinkIdentityDialog
            open={dialog?.action === 'link'}
            onOpenChange={closeDialog}
            resumed={resumedFor('link')}
            providerName={methods.providerName}
            mfaEnabled={status?.enabled === true}
          />
        </>
      )}
    </div>
  )
}

/**
 * Two-factor authentication: whether it is on, the recovery codes left, and the one action that
 * matters now, turning it on being the screen's primary action while it is off.
 */
function TwoFactorCard() {
  const { t } = useTranslation()
  const { data: status, isLoading } = useMfaStatus()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const desktopLockEnabled = useAppStore((s) => s.desktopLockEnabled)
  // On the desktop app the code guards the lock's password: there is none to guard without it.
  const requiresDesktopLock = desktopMode && !desktopLockEnabled
  const [enrollOpen, setEnrollOpen] = useState(false)
  const [disableOpen, setDisableOpen] = useState(false)
  const [regenerateOpen, setRegenerateOpen] = useState(false)
  const enabled = status?.enabled === true

  return (
    <Card padding={5}>
      <CardHeader title={t('settings.mfaStatus')} hint={t('settings.mfaHint')} />
      {isLoading ? (
        <Skeleton height={44} />
      ) : (
        <div className="@container">
          <ActionRow
            icon={enabled ? ShieldCheck : ShieldSlash}
            label={
              <Badge
                variant={enabled ? 'success' : 'neutral'}
                label={enabled ? t('settings.mfaEnabled') : t('settings.mfaDisabled')}
              />
            }
            description={enabled
              ? t('settings.mfaRecoveryCodesRemaining', { count: status?.remainingRecoveryCodes ?? 0 })
              : requiresDesktopLock ? t('desktop.lock.mfaRequiresLock') : undefined}
          >
            {enabled ? (
              <>
                <Button
                  label={t('settings.mfaRegenerate')}
                  icon={<Icon icon={Key} />}
                  variant="secondary"
                  size="sm"
                  onClick={() => setRegenerateOpen(true)}
                  className="picsou-touch-hit"
                />
                <Button
                  label={t('settings.mfaDisable')}
                  variant="secondary"
                  size="sm"
                  onClick={() => setDisableOpen(true)}
                  className="picsou-touch-hit"
                />
              </>
            ) : (
              <Button
                label={t('settings.mfaEnable')}
                variant="primary"
                size="sm"
                isDisabled={requiresDesktopLock}
                onClick={() => setEnrollOpen(true)}
                className="picsou-touch-hit"
              />
            )}
          </ActionRow>
        </div>
      )}

      <MfaEnrollDialog open={enrollOpen && !requiresDesktopLock} onOpenChange={setEnrollOpen} />
      <MfaDisableDialog open={disableOpen} onOpenChange={setDisableOpen} />
      <RecoveryCodesDialog open={regenerateOpen} onOpenChange={setRegenerateOpen} />
    </Card>
  )
}
