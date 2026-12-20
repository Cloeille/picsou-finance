import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Plus, X } from '@phosphor-icons/react'
import { formatApiError } from '@/lib/errors'
import { isPlainHttpRemote } from '@/features/accessKeys/transport'
import { toOrigin } from '@/features/admin/origin'
import { useSubmitSecurity } from '@/features/setup/hooks'
import { SetupHeader } from './components/SetupHeader'

/**
 * Step 2, security: the addresses Picsou answers a signed-in browser from, and whether the
 * session cookie is kept to HTTPS. Filled from the address the wizard is open at, so most people
 * only press Continue. The cookie switch starts on only over HTTPS: over plain HTTP a Secure
 * cookie never comes back, and the next sign-in would fail. The same two settings live in
 * Administration afterwards, written the same way.
 */
export function SetupStepSecurity() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const submit = useSubmitSecurity()
  const originsId = useId()
  const secureHintId = useId()

  const [origins, setOrigins] = useState(() => [typeof window !== 'undefined' ? window.location.origin : ''])
  const [secureCookies, setSecureCookies] = useState(
    () => typeof window !== 'undefined' && window.location.protocol === 'https:',
  )
  // Set by a press of Continue: the addresses then say under themselves what is wrong.
  const [submitted, setSubmitted] = useState(false)

  const filled = origins.filter((o) => o.trim().length > 0)
  const normalized = filled.map(toOrigin)
  const valid = filled.length > 0 && normalized.every((o) => o !== null)
  const originError = (value: string) =>
    submitted && value.trim().length > 0 && toOrigin(value) === null ? t('setup.security.originFormat') : undefined

  function onSubmit(event: React.FormEvent) {
    event.preventDefault()
    setSubmitted(true)
    if (!valid) {
      // The focus goes to the first field that says what is wrong, once it has rendered.
      const form = event.currentTarget as HTMLFormElement
      requestAnimationFrame(() => form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus())
      return
    }
    if (submit.isPending) return
    submit.mutate(
      { allowedOrigins: [...new Set(normalized as string[])], secureCookies },
      { onSuccess: () => navigate('/setup/integrations') },
    )
  }

  return (
    <div className="mx-auto flex w-full max-w-md flex-col gap-8">
      <SetupHeader title={t('setup.security.title')}>{t('setup.security.subtitle')}</SetupHeader>

      <form onSubmit={onSubmit} className="flex flex-col gap-6" noValidate>
        <div role="group" aria-labelledby={originsId} className="flex flex-col gap-3">
          <div className="flex flex-col gap-1">
            <Text id={originsId} weight="medium">{t('setup.security.originsLabel')}</Text>
            <Text type="supporting" color="secondary">{t('setup.security.originsHint')}</Text>
          </div>
          {origins.map((origin, index) => {
            const error = originError(origin)
            return (
              <div key={index} className="flex items-start gap-1">
                <div className="min-w-0 flex-1">
                  <TextInput
                    label={t('setup.security.originLabel', { index: index + 1 })}
                    isLabelHidden
                    placeholder="https://picsou.example.com"
                    value={origin}
                    onChange={(value) => setOrigins((prev) => prev.map((item, i) => (i === index ? value : item)))}
                    status={error ? { type: 'error', message: error } : undefined}
                    width="100%"
                    inputMode="url"
                    autoCapitalize="none"
                    hasAutoCorrect={false}
                    hasSpellCheck={false}
                  />
                </div>
                {origins.length > 1 && (
                  <Button
                    type="button"
                    variant="ghost"
                    isIconOnly
                    icon={<Icon icon={X} />}
                    label={t('setup.security.originRemove', { index: index + 1 })}
                    onClick={() => setOrigins((prev) => prev.filter((_, i) => i !== index))}
                  />
                )}
              </div>
            )
          })}
          {submitted && filled.length === 0 && (
            <Text role="alert" type="supporting" color="inherit" className="text-destructive">
              {t('setup.security.originRequired')}
            </Text>
          )}
          <div>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              icon={<Icon icon={Plus} />}
              label={t('setup.security.originAdd')}
              onClick={() => setOrigins((prev) => [...prev, ''])}
            />
          </div>
        </div>

        <div className="flex items-start justify-between gap-4 border-t border-border pt-5">
          <div className="flex min-w-0 flex-col gap-1">
            <Text weight="medium">{t('setup.security.secureCookiesLabel')}</Text>
            <Text id={secureHintId} type="supporting" color="secondary">{t('setup.security.secureCookiesHint')}</Text>
          </div>
          <Switch
            label={t('setup.security.secureCookiesLabel')}
            isLabelHidden
            aria-describedby={secureHintId}
            value={secureCookies}
            onChange={setSecureCookies}
          />
        </div>
        {secureCookies && isPlainHttpRemote(window.location) && (
          <Banner
            status="warning"
            title={t('admin.security.secureCookiesHttpWarning')}
            description={t('admin.security.secureCookiesHttpWarningDetail')}
          />
        )}

        {submit.error && (
          <Banner role="alert" status="error" title={formatApiError(submit.error, t, 'setup.security.submitError')} />
        )}

        <Button type="submit" label={t('setup.security.cta')} variant="primary" isLoading={submit.isPending} className="w-full" />
      </form>
    </div>
  )
}
