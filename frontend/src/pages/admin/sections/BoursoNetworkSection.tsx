import { useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { CardHeader } from '@/components/shared/CardHeader'
import { extractErrorMessage, getErrorStatus } from '@/lib/errors'
import { useUpdateBoursoProxy } from '@/features/admin/hooks'
import type { AdminBoursoNetworkSettings } from '@/features/admin/api'

const HTTP_URL_RE = /^https?:\/\//i

function proxyUrlError(value: string): boolean {
  if (value.length > 512 || !HTTP_URL_RE.test(value)) return true
  try {
    const parsed = new URL(value)
    return (
      (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') ||
      parsed.hostname.length === 0 ||
      (parsed.pathname !== '' && parsed.pathname !== '/') ||
      value.includes('?') ||
      value.includes('#')
    )
  } catch {
    return true
  }
}

export function BoursoNetworkSection({ settings }: { settings: AdminBoursoNetworkSettings }) {
  const { t } = useTranslation()
  const update = useUpdateBoursoProxy()
  const [url, setUrl] = useState('')

  const trimmed = url.trim()
  const invalid = trimmed.length > 0 && proxyUrlError(trimmed)
  const serverInvalid = getErrorStatus(update.error) === 422
  const fieldInvalid = invalid || serverInvalid
  const serverError = update.error && !serverInvalid ? extractErrorMessage(update.error) : null

  function onSubmit(event: FormEvent) {
    event.preventDefault()
    if (!trimmed || invalid) return
    update.mutate(trimmed, {
      onSuccess: () => {
        setUrl('')
        toast.success(t('admin.boursoNetwork.saved'))
      },
    })
  }

  function onClear() {
    update.mutate(null, {
      onSuccess: () => {
        setUrl('')
        toast.success(t('admin.boursoNetwork.cleared'))
      },
    })
  }

  function onChange(value: string) {
    setUrl(value)
    update.reset()
  }

  return (
    <Card padding={5}>
      <CardHeader title={t('admin.boursoNetwork.title')} hint={t('admin.boursoNetwork.description')} />
      <form onSubmit={onSubmit} className="flex flex-col gap-4" noValidate>
        {settings.proxyConfigured && (
          <Text type="supporting" color="secondary">
            {t('admin.boursoNetwork.configured', { host: settings.proxyHost ?? '—' })}
          </Text>
        )}

        <div className="sm:max-w-md">
          <TextInput
            label={t('admin.boursoNetwork.urlLabel')}
            type="url"
            inputMode="url"
            autoComplete="off"
            hasAutoCorrect={false}
            hasSpellCheck={false}
            value={url}
            onChange={onChange}
            placeholder={t('admin.boursoNetwork.urlPlaceholder')}
            status={fieldInvalid ? { type: 'error', message: t('admin.boursoNetwork.invalid') } : undefined}
            width="100%"
          />
        </div>

        {serverError && (
          <Banner status="error" title={t('common.error')} description={serverError} role="alert" />
        )}

        <div className="flex flex-wrap gap-2">
          <Button
            type="submit"
            variant="primary"
            label={t('admin.boursoNetwork.save')}
            isDisabled={update.isPending || !trimmed || invalid}
            isLoading={update.isPending}
          />
          {settings.proxyConfigured && (
            <Button
              type="button"
              variant="secondary"
              label={t('admin.boursoNetwork.clear')}
              isDisabled={update.isPending}
              onClick={onClear}
            />
          )}
        </div>
      </form>
    </Card>
  )
}
