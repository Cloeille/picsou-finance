import { useState } from 'react'
import { useParams, useNavigate, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Divider } from '@astryxdesign/core/Divider'
import { Icon } from '@astryxdesign/core/Icon'
import { Link } from '@astryxdesign/core/Link'
import { Text } from '@astryxdesign/core/Text'
import { Key } from '@phosphor-icons/react'
import { authApi } from '@/features/auth/api'
import { ssoErrorMessage } from '@/features/sso/errors'
import { useSsoInfo } from '@/features/sso/hooks'
import { submitSsoStart } from '@/features/sso/start'
import { formatApiError, getErrorStatus } from '@/lib/errors'
import { FieldToggle, PasswordField } from '@/components/shared/AuthFields'
import { PublicCard, PublicPage } from '@/components/shared/PublicPage'

const MIN_PASSWORD_LENGTH = 8

/**
 * Where an invitation link leads: the new member acknowledges that the administrator can read
 * everything on the instance, then chooses a password or activates through the instance's SSO.
 * The acknowledgement guards both ways in, so either button says it is missing under the box.
 */
export function ActivationPage() {
  const { t } = useTranslation()
  const { token } = useParams<{ token: string }>()
  const [searchParams] = useSearchParams()
  const navigate = useNavigate()
  const ssoInfo = useSsoInfo()
  const sso = ssoInfo.data?.enabled ? ssoInfo.data : null
  const [password, setPassword] = useState('')
  const [confirmPassword, setConfirmPassword] = useState('')
  const [showPasswords, setShowPasswords] = useState(false)
  const [acknowledged, setAcknowledged] = useState(false)
  // Set by either button while the box is unticked: the box then says so under itself.
  const [ackAsked, setAckAsked] = useState(false)
  // Set by a press of Activate: the password fields then say what is wrong under themselves.
  const [submitted, setSubmitted] = useState(false)
  // A refusal from the identity provider's round trip arrives in the address; it heads the card.
  const [ssoError] = useState<string | null>(() => {
    const code = searchParams.get('ssoError')
    return code ? ssoErrorMessage(t, code) : null
  })
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)
  const [success, setSuccess] = useState(false)

  const tooShort = password.length < MIN_PASSWORD_LENGTH
  const mismatch = password !== confirmPassword

  const startSso = () => {
    if (!acknowledged) {
      setAckAsked(true)
      return
    }
    submitSsoStart({ intent: 'activate', token, ack: true })
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    setError(null)
    setSubmitted(true)
    if (!acknowledged) setAckAsked(true)
    if (!acknowledged || tooShort || mismatch) {
      // The focus goes to the first field that says what is wrong, once it has rendered.
      const form = e.currentTarget as HTMLFormElement
      requestAnimationFrame(() => form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus())
      return
    }
    if (loading) return
    if (!token) {
      setError(t('activation.errors.invalidLink'))
      return
    }

    setLoading(true)
    try {
      await authApi.activate(token, password, true)
      setSuccess(true)
      setTimeout(() => navigate('/login'), 2000)
    } catch (err: unknown) {
      // An unknown token answers 401 and an expired one 400: a dead link, not an expired session.
      const status = getErrorStatus(err)
      setError(
        status === 400 || status === 401
          ? t('activation.errors.failed')
          : formatApiError(err, t, 'activation.errors.failed'),
      )
    } finally {
      setLoading(false)
    }
  }

  if (success) {
    return (
      <PublicPage>
        <PublicCard title={t('activation.successTitle')} subtitle={t('activation.successRedirect')}>
          <span className="self-center">
            <Link href="/login" isStandalone>{t('activation.successLink')}</Link>
          </span>
        </PublicCard>
      </PublicPage>
    )
  }

  return (
    <PublicPage width={440}>
      <PublicCard
        title={t('activation.title')}
        subtitle={sso ? t('activation.subtitleSso', { provider: sso.providerName }) : t('activation.subtitle')}
      >
        {ssoError && <Banner role="alert" status="error" title={ssoError} />}

        <div className="flex flex-col gap-3">
          <div className="flex flex-col gap-1">
            <Text weight="medium">{t('activation.noticeTitle')}</Text>
            <Text color="secondary">{t('activation.noticeBody')}</Text>
          </div>
          <CheckboxInput
            label={t('activation.acknowledge')}
            value={acknowledged}
            onChange={(checked) => {
              setAcknowledged(checked)
              if (checked) setAckAsked(false)
            }}
            status={ackAsked && !acknowledged ? { type: 'error', message: t('activation.errors.acknowledgeRequired') } : undefined}
          />
        </div>

        {ssoInfo.isError && (
          <Banner
            role="alert"
            status="error"
            title={t('auth.sso.infoError')}
            endContent={
              <Button label={t('common.retry')} variant="secondary" size="sm" onClick={() => void ssoInfo.refetch()} />
            }
          />
        )}
        {sso && (
          <>
            <Button
              label={t('activation.ssoButton', { provider: sso.providerName })}
              variant="secondary"
              icon={<Icon icon={Key} />}
              onClick={startSso}
              className="w-full"
            />
            <Divider label={t('auth.sso.or')} />
          </>
        )}

        <form noValidate onSubmit={handleSubmit} className="flex flex-col gap-5">
          <PasswordField
            label={t('activation.password')}
            description={t('activation.passwordHint')}
            value={password}
            onChange={setPassword}
            autoComplete="new-password"
            revealed={showPasswords}
            error={submitted && tooShort ? t('activation.errors.passwordTooShort') : undefined}
          />
          <div className="flex flex-col gap-2">
            <PasswordField
              label={t('activation.confirmPassword')}
              value={confirmPassword}
              onChange={setConfirmPassword}
              autoComplete="new-password"
              revealed={showPasswords}
              error={submitted && !tooShort && mismatch ? t('activation.errors.passwordMismatch') : undefined}
            />
            <FieldToggle
              label={showPasswords ? t('activation.hidePasswords') : t('activation.showPasswords')}
              onClick={() => setShowPasswords(v => !v)}
            />
          </div>

          {error && <Banner role="alert" status="error" title={error} />}

          <Button type="submit" label={t('activation.submit')} variant="primary" isLoading={loading} className="w-full" />
        </form>
      </PublicCard>
    </PublicPage>
  )
}
