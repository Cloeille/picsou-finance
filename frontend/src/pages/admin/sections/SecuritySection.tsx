import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Icon } from '@astryxdesign/core/Icon'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { ArrowClockwise, Plus, X } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { isPlainHttpRemote } from '@/features/accessKeys/transport'
import type { AdminSecuritySettings } from '@/features/admin/api'
import { useReloadCorsFromEnv, useUpdateSecurity } from '@/features/admin/hooks'
import { toOrigin } from '@/features/admin/origin'
import { extractErrorMessage } from '@/lib/errors'

const sameList = (a: string[], b: string[]) => a.length === b.length && a.every((item, i) => item === b[i])

/**
 * Administration → Members and access, "Site access": the addresses Picsou answers a signed-in
 * browser from (CORS origins), and whether the session cookie is kept to HTTPS. One save for
 * both; the server's own list, from its environment, is behind "Advanced".
 */
export function SecuritySection({ settings }: { settings: AdminSecuritySettings }) {
  const { t } = useTranslation()
  const update = useUpdateSecurity()
  const reloadCors = useReloadCorsFromEnv()
  const originsId = useId()
  const secureHintId = useId()

  // What the server holds, against which the form is dirty.
  const [saved, setSaved] = useState(settings)
  const [origins, setOrigins] = useState(settings.allowedOrigins)
  const [secureCookies, setSecureCookies] = useState(settings.secureCookies)
  const [triedInvalid, setTriedInvalid] = useState(false)
  const dirty = !sameList(origins, saved.allowedOrigins) || secureCookies !== saved.secureCookies

  // A refetch (another tab, the env reload) is taken in only while nothing is being edited, and
  // only when it says something new: the fields keep their focus otherwise.
  const [lastSettings, setLastSettings] = useState(settings)
  if (settings !== lastSettings) {
    setLastSettings(settings)
    const changed = !sameList(settings.allowedOrigins, lastSettings.allowedOrigins) || settings.secureCookies !== lastSettings.secureCookies
    if (changed && !dirty) {
      setSaved(settings)
      setOrigins(settings.allowedOrigins)
      setSecureCookies(settings.secureCookies)
    }
  }

  const filled = origins.filter((o) => o.trim().length > 0)
  const normalized = filled.map(toOrigin)
  const valid = filled.length > 0 && normalized.every((o) => o !== null)
  const fieldInvalid = (value: string) => triedInvalid && value.trim().length > 0 && toOrigin(value) === null

  function submit(event: React.FormEvent) {
    event.preventDefault()
    if (!valid) {
      setTriedInvalid(true)
      return
    }
    setTriedInvalid(false)
    const payload = { allowedOrigins: [...new Set(normalized as string[])], secureCookies }
    update.mutate(payload, {
      onSuccess: () => {
        setSaved(payload)
        setOrigins(payload.allowedOrigins)
        toast.success(t('admin.security.saved'))
      },
    })
  }

  function reloadFromEnv() {
    reloadCors.mutate(undefined, {
      onSuccess: (data) => {
        // The server replaced the stored list; an unsaved HTTPS choice stays a pending edit.
        setSaved({ allowedOrigins: data.allowedOrigins, secureCookies: saved.secureCookies })
        setOrigins(data.allowedOrigins)
        setTriedInvalid(false)
        toast.success(t('admin.security.reloadFromEnvDone'))
      },
    })
  }

  return (
    <Card padding={5}>
      <CardHeader title={t('admin.security.title')} hint={t('admin.security.description')} />
      <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
        <div role="group" aria-labelledby={originsId} className="flex flex-col gap-3">
          <div className="flex flex-col gap-1">
            <Text id={originsId} weight="medium">{t('admin.security.originsLabel')}</Text>
            <Text type="supporting" color="secondary">{t('admin.security.originsHint')}</Text>
          </div>
          {origins.map((origin, index) => (
            <div key={index} className="flex items-center gap-1">
              <div className="min-w-0 flex-1 sm:max-w-md">
                <TextInput
                  label={t('admin.security.originLabel', { index: index + 1 })}
                  isLabelHidden
                  placeholder="https://picsou.example.com"
                  value={origin}
                  onChange={(value) => setOrigins((prev) => prev.map((item, i) => (i === index ? value : item)))}
                  status={fieldInvalid(origin) ? { type: 'error' } : undefined}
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
                  size="sm"
                  isIconOnly
                  icon={<Icon icon={X} />}
                  className="picsou-touch-hit"
                  label={t('admin.security.originRemove', { index: index + 1 })}
                  onClick={() => setOrigins((prev) => prev.filter((_, i) => i !== index))}
                />
              )}
            </div>
          ))}
          {triedInvalid && !valid && (
            <Text role="alert" type="supporting" color="inherit" className="text-destructive">
              {t('admin.security.originsInvalid')}
            </Text>
          )}
          <div>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              icon={<Icon icon={Plus} />}
              className="picsou-touch-hit"
              label={t('admin.security.originAdd')}
              onClick={() => setOrigins((prev) => [...prev, ''])}
            />
          </div>
        </div>

        <div className="flex items-start justify-between gap-4 border-t border-border pt-5">
          <div className="flex min-w-0 flex-col gap-1">
            <Text weight="medium">{t('admin.security.secureCookiesLabel')}</Text>
            <Text id={secureHintId} type="supporting" color="secondary">{t('admin.security.secureCookiesHint')}</Text>
          </div>
          <Switch
            label={t('admin.security.secureCookiesLabel')}
            isLabelHidden
            aria-describedby={secureHintId}
            value={secureCookies}
            onChange={setSecureCookies}
          />
        </div>
        {/* A browser drops a Secure cookie sent over plain HTTP: whoever signs in next from
            this address would be turned away. Not on localhost, which browsers treat as secure. */}
        {secureCookies && isPlainHttpRemote(window.location) && (
          <Banner
            status="warning"
            title={t('admin.security.secureCookiesHttpWarning')}
            description={t('admin.security.secureCookiesHttpWarningDetail')}
          />
        )}

        <Collapsible trigger={<Text weight="medium">{t('admin.security.advanced')}</Text>} defaultIsOpen={false}>
          <div className="flex flex-col items-start gap-3 pt-2">
            <Text type="supporting" color="secondary">{t('admin.security.reloadFromEnvHint')}</Text>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              icon={<Icon icon={ArrowClockwise} />}
              className="picsou-touch-hit"
              label={t('admin.security.reloadFromEnv')}
              isLoading={reloadCors.isPending}
              onClick={reloadFromEnv}
            />
            {reloadCors.error && (
              <Banner status="error" title={t('common.error')} description={extractErrorMessage(reloadCors.error)} role="alert" />
            )}
          </div>
        </Collapsible>

        {update.error && (
          <Banner status="error" title={t('common.error')} description={extractErrorMessage(update.error)} role="alert" />
        )}

        <div className="flex justify-end">
          <Button type="submit" variant="primary" label={t('common.save')} isLoading={update.isPending} isDisabled={!dirty} />
        </div>
      </form>
    </Card>
  )
}
