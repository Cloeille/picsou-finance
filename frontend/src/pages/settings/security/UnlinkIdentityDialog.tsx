import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { LinkBreak } from '@phosphor-icons/react'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import type { LinkedIdentity } from '@/features/sso/api'
import { formatSsoApiError } from '@/features/sso/errors'
import { useUnlinkIdentity } from '@/features/sso/hooks'
import { getErrorCode } from '@/lib/errors'
import { ReauthPanel } from './ReauthPanel'
import { SecurityDialog } from './SecurityDialog'
import { IdentityLabel } from './SignInMethodsCard'

interface UnlinkIdentityDialogProps {
  /** The identity to unlink; the dialog is open while it is set. */
  identity: LinkedIdentity | null
  onOpenChange: (open: boolean) => void
  /** Back from the IdP re-authentication: open on the final confirmation. */
  resumed: boolean
  providerName: string
}

/** Unlinks one provider account from the member's, after the member confirmed who they are. */
export function UnlinkIdentityDialog({ identity, onOpenChange, resumed, providerName }: UnlinkIdentityDialogProps) {
  return (
    <SecurityDialog open={identity !== null} onOpenChange={onOpenChange}>
      {identity && (
        <UnlinkSteps
          key={identity.id}
          identity={identity}
          providerName={providerName}
          resumed={resumed}
          onDone={() => onOpenChange(false)}
        />
      )}
    </SecurityDialog>
  )
}

function UnlinkSteps({
  identity,
  providerName,
  resumed,
  onDone,
}: {
  identity: LinkedIdentity
  providerName: string
  resumed: boolean
  onDone: () => void
}) {
  const { t } = useTranslation()
  const unlink = useUnlinkIdentity()
  const [confirmed, setConfirmed] = useState(resumed)
  const [expired, setExpired] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const frame = {
    title: t('settings.signInMethods.unlinkTitle'),
    subtitle: t('settings.signInMethods.unlinkDesc', { provider: providerName }),
    onClose: onDone,
  }
  // The account in question, named before anything is asked: a member may have linked several.
  const account = (
    <Text weight="medium" className="break-words">
      <IdentityLabel identity={identity} providerName={providerName} />
    </Text>
  )

  if (!confirmed) {
    return (
      <ReauthPanel {...frame} action={`unlink-${identity.id}`} expired={expired} onConfirmed={() => setConfirmed(true)}>
        {account}
      </ReauthPanel>
    )
  }

  const handleConfirm = async () => {
    setError(null)
    try {
      await unlink.mutateAsync(identity.id)
      onDone()
    } catch (err: unknown) {
      if (getErrorCode(err) === 'REAUTH_FAILED') {
        setExpired(true)
        setConfirmed(false)
      } else {
        setError(formatSsoApiError(err, t))
      }
    }
  }

  return (
    <DialogLayout
      {...frame}
      error={error}
      footer={
        <DialogActions>
          <Button label={t('common.cancel')} variant="secondary" onClick={onDone} className="picsou-touch-hit" />
          <Button
            label={t('settings.signInMethods.unlink')}
            icon={<Icon icon={LinkBreak} />}
            variant="destructive"
            isLoading={unlink.isPending}
            onClick={() => void handleConfirm()}
            className="picsou-touch-hit"
          />
        </DialogActions>
      }
    >
      {account}
    </DialogLayout>
  )
}
