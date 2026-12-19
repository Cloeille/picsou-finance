import { useEffect, useEffectEvent, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { IdentificationCard, LinkBreak, LinkSimple, Password } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { DialogLayout } from '@/components/shared/DialogForm'
import { authApi } from '@/features/auth/api'
import type { LinkedIdentity } from '@/features/sso/api'
import { formatSsoApiError } from '@/features/sso/errors'
import { useSignInMethods } from '@/features/sso/hooks'
import { submitSsoStart } from '@/features/sso/start'
import { useMounted } from '@/hooks/use-mounted'
import { getErrorCode } from '@/lib/errors'
import { restartSsoRevalidation } from '@/lib/sso-revalidate'
import { formatDateTime } from '@/lib/utils'
import { ActionRow } from './ActionRow'
import { ReauthPanel, type CredentialAction } from './ReauthPanel'
import { SecurityDialog } from './SecurityDialog'

/**
 * How the member signs in: the password and each provider account linked to theirs, with what
 * can be turned off, unlinked or added. Nothing at all on an instance without a sign-in provider
 * where the member only has a password: there is nothing to choose.
 */
export function SignInMethodsCard({ onAction }: { onAction: (action: CredentialAction) => void }) {
  const { t } = useTranslation()
  const { data: methods, isPending, error } = useSignInMethods()
  const hintId = useId()

  if (isPending) {
    return (
      <Card padding={5}>
        <Skeleton height={96} />
      </Card>
    )
  }
  if (!methods) {
    return (
      <Card padding={5}>
        <CardHeader title={t('settings.signInMethods.title')} />
        <Banner status="error" title={formatSsoApiError(error, t) ?? t('common.error')} role="alert" />
      </Card>
    )
  }
  // Without SSO there is no SSO UI, and a password-only account has nothing to manage here.
  if (!methods.ssoEnabled && methods.hasPassword && methods.identities.length === 0) return null

  const provider = methods.providerName
  const canTurnOff = methods.ssoEnabled && methods.identities.some(i => i.currentIssuer && Boolean(i.lastLoginAt))
  const currentIssuerCount = methods.identities.filter(i => i.currentIssuer).length
  // Same rule as the server: an account without a password keeps one identity of the current issuer.
  const isLastMethod = (identity: LinkedIdentity) =>
    !methods.hasPassword && currentIssuerCount - (identity.currentIssuer ? 1 : 0) === 0
  const passwordHintId = `${hintId}-password`

  return (
    <Card padding={5}>
      <CardHeader title={t('settings.signInMethods.title')} />
      <div className="@container divide-y divide-border">
        <ActionRow
          icon={Password}
          label={t('settings.signInMethods.password')}
          description={methods.hasPassword
            ? t('settings.signInMethods.passwordOn')
            : t('settings.signInMethods.passwordOff', { provider })}
          note={methods.hasPassword && !canTurnOff ? t('settings.signInMethods.turnOffHint', { provider }) : undefined}
          noteId={passwordHintId}
        >
          {methods.hasPassword ? (
            // The row names the password, so the button says only what it does; its accessible
            // name keeps the whole action for a list of the page's buttons.
            <Button
              label={t('settings.signInMethods.turnOffShort')}
              aria-label={t('settings.signInMethods.turnOff')}
              variant="secondary"
              size="sm"
              isDisabled={!canTurnOff}
              aria-describedby={canTurnOff ? undefined : passwordHintId}
              onClick={() => onAction('remove-password')}
              className="picsou-touch-hit"
            />
          ) : (
            <Button
              label={t('settings.signInMethods.setPassword')}
              variant="secondary"
              size="sm"
              onClick={() => onAction('set-password')}
              className="picsou-touch-hit"
            />
          )}
        </ActionRow>
        {methods.identities.map(identity => {
          const locked = isLastMethod(identity)
          const lockedHintId = `${hintId}-${identity.id}`
          return (
            <ActionRow
              key={identity.id}
              icon={IdentificationCard}
              label={<IdentityLabel identity={identity} providerName={provider} />}
              description={identity.lastLoginAt
                ? `${t('common.labelColon', { label: t('settings.signInMethods.lastSignIn') })} ${formatDateTime(identity.lastLoginAt)}`
                : t('settings.signInMethods.neverUsed')}
              note={locked ? t('settings.signInMethods.unlinkHint') : undefined}
              noteId={lockedHintId}
            >
              <Button
                label={t('settings.signInMethods.unlink')}
                icon={<Icon icon={LinkBreak} />}
                variant="secondary"
                size="sm"
                isDisabled={locked}
                aria-describedby={locked ? lockedHintId : undefined}
                onClick={() => onAction(`unlink-${identity.id}`)}
                className="picsou-touch-hit"
              />
            </ActionRow>
          )
        })}
      </div>
      {(methods.adminGroupManaged || methods.ssoEnabled) && (
        <div className="mt-4 flex flex-col gap-3 border-t border-border pt-4 sm:flex-row sm:items-center sm:justify-between">
          {methods.adminGroupManaged && (
            <Text type="supporting" color="secondary">
              {t('settings.signInMethods.adminGroupNote', { provider })}
            </Text>
          )}
          {methods.ssoEnabled && (
            <div className="sm:ml-auto [&>*]:w-full sm:[&>*]:w-auto">
              <Button
                label={t('settings.signInMethods.link', { provider })}
                icon={<Icon icon={LinkSimple} />}
                variant="secondary"
                size="sm"
                onClick={() => onAction('link')}
                className="picsou-touch-hit"
              />
            </div>
          )}
        </div>
      )}
    </Card>
  )
}

export function IdentityLabel({ identity, providerName }: { identity: LinkedIdentity; providerName: string }) {
  const { t } = useTranslation()
  return identity.email ?? identity.displayName ?? t('settings.signInMethods.identityFallback', { provider: providerName })
}

interface LinkIdentityDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Back from the IdP re-authentication of a password-less account: link right away. */
  resumed: boolean
  providerName: string
  mfaEnabled: boolean
}

export function LinkIdentityDialog({ open, onOpenChange, resumed, providerName, mfaEnabled }: LinkIdentityDialogProps) {
  return (
    <SecurityDialog open={open} onOpenChange={onOpenChange}>
      <LinkSteps resumed={resumed} providerName={providerName} mfaEnabled={mfaEnabled} close={() => onOpenChange(false)} />
    </SecurityDialog>
  )
}

function LinkSteps({
  resumed,
  providerName,
  mfaEnabled,
  close,
}: {
  resumed: boolean
  providerName: string
  mfaEnabled: boolean
  close: () => void
}) {
  const { t } = useTranslation()
  const [redirecting, setRedirecting] = useState(resumed)
  const [error, setError] = useState<string | null>(null)
  const resumeHandled = useRef(false)
  const mounted = useMounted()
  const frame = {
    title: t('settings.signInMethods.linkTitle', { provider: providerName }),
    subtitle: t('settings.signInMethods.linkDesc', { provider: providerName }),
    onClose: close,
  }

  const startLink = async () => {
    setRedirecting(true)
    setError(null)
    try {
      // A fresh access token keeps the start guard and the IdP callback authenticated.
      await authApi.refresh()
      if (mounted.current) submitSsoStart({ intent: 'link', redirect: '/settings' })
    } catch (err: unknown) {
      if (!mounted.current) return
      if (getErrorCode(err) === 'SSO_REVALIDATE') {
        restartSsoRevalidation('/settings')
        return
      }
      setRedirecting(false)
      setError(formatSsoApiError(err, t))
    }
  }

  const startResumedLink = useEffectEvent(() => void startLink())
  useEffect(() => {
    if (!resumed || resumeHandled.current) return
    resumeHandled.current = true
    startResumedLink()
  }, [resumed])

  // Back from the IdP can restore this page from the back/forward cache, spinner included.
  useEffect(() => {
    const onPageShow = (event: PageTransitionEvent) => {
      if (event.persisted) setRedirecting(false)
    }
    window.addEventListener('pageshow', onPageShow)
    return () => window.removeEventListener('pageshow', onPageShow)
  }, [])

  if (redirecting) {
    return (
      <DialogLayout {...frame}>
        <div role="status" className="flex items-center gap-2">
          <Spinner size="sm" aria-hidden="true" />
          <Text type="supporting" color="secondary">{t('auth.sso.redirecting')}</Text>
        </div>
      </DialogLayout>
    )
  }
  return (
    <ReauthPanel {...frame} action="link" onConfirmed={() => void startLink()}>
      {mfaEnabled && (
        <Text type="supporting" color="secondary">
          {t('settings.signInMethods.linkMfaNote', { provider: providerName })}
        </Text>
      )}
      {/* The link itself failed after the identity was confirmed. */}
      {error && <Banner status="error" title={error} role="alert" />}
    </ReauthPanel>
  )
}
