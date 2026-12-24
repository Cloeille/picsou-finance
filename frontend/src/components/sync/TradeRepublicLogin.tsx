import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { ConnectorField, ConnectorSubmit } from './ConnectorControls'
import { DeviceMobile } from '@phosphor-icons/react'
import { useInitiateTrAuth, useCompleteTrAuth, useLostTrConfirmation, useReconnectTrAuth } from '@/features/sync/hooks'
import { useConnectorError } from '@/features/sync/use-connector-error'
import { isLostConfirmation } from '@/features/sync/use-lost-confirmation'
import { ConnectorErrorCard } from './ConnectorDiagnostic'
import { TrAppConfirmation } from '@/components/sync/TrAppConfirmation'
import { extractTypedErrorCode } from '@/lib/connector-report'
import { formatTrAuthError, isTrAttemptOverError, isTrInvalidSessionStateError } from '@/lib/errors'
import { TR_AUTHENTICATOR_CODE_LENGTH, TR_PIN_MAX_LENGTH, TR_VERIFICATION_CODE_LENGTH } from '@/lib/constants'
import type { TrAuthInitResponse } from '@/types/api'

/** `AWAITING_APP` has no form: `auth/complete` stays open until the member confirms in the app. */
type TrAuthState = 'IDLE' | 'AWAITING_APP' | 'AWAITING_TAN'

interface TradeRepublicLoginProps {
  /** Called once the login is confirmed (in the app or with the code). */
  onConnected?: () => void
  /** `modal`: add-account wizard and dialogs, where the first field takes the focus. `page`: Sync tab. */
  variant: 'page' | 'modal'
  /**
   * Masked phone stored with an expired session. When set, the form asks for the PIN or password
   * only and reconnects through `auth/reconnect`; it falls back to the full form when the
   * backend has no phone to reuse or the member picks another number.
   */
  maskedPhone?: string | null
}

export function TradeRepublicLogin({ onConnected, variant, maskedPhone = null }: TradeRepublicLoginProps) {
  const { t } = useTranslation()
  const modal = variant === 'modal'
  const [authState, setAuthState] = useState<TrAuthState>('IDLE')
  const [phone, setPhone] = useState('')
  const [pin, setPin] = useState('')
  const [tan, setTan] = useState('')
  const [processId, setProcessId] = useState<string | null>(null)
  const [codeLength, setCodeLength] = useState(TR_VERIFICATION_CODE_LENGTH)
  const [authenticator, setAuthenticator] = useState(false)
  const [reconnectDisabled, setReconnectDisabled] = useState(false)
  const [countdown, setCountdown] = useState(0)
  const { error: errorMsg, errorCode, setError: setErrorMsg } = useConnectorError()

  const initiateMutation = useInitiateTrAuth()
  const reconnectMutation = useReconnectTrAuth()
  const completeMutation = useCompleteTrAuth()
  const reconnecting = maskedPhone !== null && !reconnectDisabled

  function finishLogin() {
    setTan('')
    setPhone('')
    setPin('')
    setProcessId(null)
    setErrorMsg(null)
    setAuthState('IDLE')
    onConnected?.()
  }

  const watchLostConfirmation = useLostTrConfirmation(authState === 'AWAITING_APP')

  /** With `startedAt`, there is no code: the request stays open until the member confirms in the app. */
  function completeLogin(id: string, { code, startedAt }: { code?: string; startedAt?: string }) {
    completeMutation.mutate(
      { processId: id, tan: code },
      {
        onSuccess: finishLogin,
        onError: (err: unknown) => {
          if (startedAt !== undefined && isLostConfirmation(err)) {
            watchLostConfirmation(startedAt, {
              onConnected: finishLogin,
              onTimeout: () => {
                setErrorMsg(t('sync.tr.errors.appValidationTimeout'), 'APP_VALIDATION_TIMEOUT')
                setProcessId(null)
                setAuthState('IDLE')
              },
            })
            return
          }
          setErrorMsg(formatTrAuthError(err, t), extractTypedErrorCode(err))
          setTan('')
          // A dead attempt (refused, timed out, ...) cannot be completed any more: start over.
          // A mistyped code leaves the attempt alive, so the code field stays.
          if (code === undefined || isTrAttemptOverError(err)) {
            setProcessId(null)
            setAuthState('IDLE')
            return
          }
          setAuthState('AWAITING_TAN')
        },
      },
    )
  }

  function startAuthStep(data: TrAuthInitResponse) {
    setProcessId(data.processId)
    setTan('')
    setErrorMsg(null)
    if (data.flow === 'confirmInApp') {
      // Nothing to type: hold the completion request open while the member confirms in the app.
      setCountdown(data.countdownInSeconds)
      setAuthState('AWAITING_APP')
      completeLogin(data.processId, { startedAt: data.startedAt })
      return
    }
    const isAuthenticator = data.flow === 'authenticator'
    setAuthenticator(isAuthenticator)
    setCodeLength(isAuthenticator ? TR_AUTHENTICATOR_CODE_LENGTH : TR_VERIFICATION_CODE_LENGTH)
    setAuthState('AWAITING_TAN')
  }

  function handleInitiate(e: React.FormEvent) {
    e.preventDefault()
    if (pin.length === 0) return
    const callbacks = {
      onSuccess: startAuthStep,
      onError: (err: unknown) => {
        if (reconnecting && isTrInvalidSessionStateError(err)) {
          // No phone stored server-side: ask for it with the full form.
          setReconnectDisabled(true)
          setPin('')
          setErrorMsg(null)
        } else {
          setErrorMsg(formatTrAuthError(err, t), extractTypedErrorCode(err))
        }
        setProcessId(null)
        setTan('')
        setAuthState('IDLE')
      },
    }
    if (reconnecting) reconnectMutation.mutate({ pin }, callbacks)
    else initiateMutation.mutate({ phoneNumber: phone, pin }, callbacks)
  }

  function handleTan(e: React.FormEvent) {
    e.preventDefault()
    if (!processId || tan.length !== codeLength) return
    completeLogin(processId, { code: tan })
  }

  // Only dismiss the banner: the mutations' onError handlers already reset
  // authState/processId appropriately per failure type. Resetting to IDLE here
  // would throw away a still-valid TAN session after a completion failure.
  function dismissError() {
    setErrorMsg(null)
  }

  const phoneField = reconnecting ? (
    <div className="flex flex-col gap-1">
      <span className="flex items-center gap-1.5">
        <Icon icon={DeviceMobile} size="sm" color="secondary" />
        <Text type="supporting" color="secondary">{t('sync.tr.reconnectPhone')}</Text>
      </span>
      <Text hasTabularNumbers data-testid="tr-masked-phone">{maskedPhone}</Text>
    </div>
  ) : (
    <ConnectorField
      id="tr-phone" kind="phone" label={t('sync.tr.phone')} placeholder="+49..."
      value={phone} onChange={setPhone} autoFocus={modal}
    />
  )

  const pinField = (
    <ConnectorField
      id="tr-pin" kind="password" label={t('sync.tr.pin')} maxLength={TR_PIN_MAX_LENGTH}
      value={pin} onChange={setPin} autoFocus={modal && reconnecting}
    />
  )

  const tanField = (
    <ConnectorField
      id="tr-tan" kind="otp" label={authenticator ? t('sync.tr.authenticatorCode') : t('sync.tr.tan')}
      minLength={codeLength} maxLength={codeLength} value={tan} onChange={setTan} autoFocus
      hint={authenticator ? t('sync.tr.authenticatorPrompt') : undefined}
    />
  )

  const initiatePending = initiateMutation.isPending || reconnectMutation.isPending
  const initiateSubmit = <ConnectorSubmit busy={initiatePending} label={t('sync.tr.connect')} layout="full" />
  const tanSubmit = (
    <ConnectorSubmit
      busy={completeMutation.isPending}
      label={t('sync.tr.connect')} layout="full"
    />
  )

  const anotherNumber = reconnecting && (
    <Button
      type="button"
      label={t('sync.tr.useAnotherNumber')}
      variant="ghost"
      size="sm"
      width="100%"
      onClick={() => {
        setReconnectDisabled(true)
        setPin('')
        setErrorMsg(null)
      }}
    />
  )

  const errorBanner = errorMsg && (
    <ConnectorErrorCard message={errorMsg} code={errorCode} connectorId="trade-republic" onRetry={dismissError} />
  )

  // No box of its own: the form sits in the add-account dialog or in the Sync page's card.
  const form = authState === 'AWAITING_APP' ? (
    <TrAppConfirmation countdownInSeconds={countdown} />
  ) : authState === 'AWAITING_TAN' ? (
    <form key="tan" onSubmit={handleTan} className="flex flex-col gap-4">
      {tanField}
      {tanSubmit}
    </form>
  ) : (
    <form key="initiate" onSubmit={handleInitiate} className="flex flex-col gap-4">
      {phoneField}
      {pinField}
      {initiateSubmit}
      {anotherNumber}
    </form>
  )

  return (
    <div className="flex flex-col gap-4">
      {errorBanner}
      {form}
    </div>
  )
}
