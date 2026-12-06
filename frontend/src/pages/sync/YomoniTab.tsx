import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { api } from '@/lib/api-client'
import { extractErrorMessage } from '@/lib/errors'
import { ACCOUNT_VIEWS, syncKeys } from '@/features/sync/keys'

export function YomoniTab() {
  const { t } = useTranslation()
  const cache = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [confirm, setConfirm] = useState(false)
  const status = useQuery({
    queryKey: syncKeys.yomoni(),
    queryFn: async () => (await api.get<{ connected: boolean; status: string | null }>('/yomoni/status')).data,
  })

  async function run(action: 'connect' | 'sync' | 'disconnect', form?: HTMLFormElement) {
    setBusy(true)
    setError('')
    try {
      if (action === 'disconnect') {
        await api.delete('/yomoni/connection')
        setConfirm(false)
      } else {
        const credentials = form && Object.fromEntries(new FormData(form))
        const response = await api.post<{ contracts: number }>(`/yomoni/${action}`, credentials)
        form?.reset()
        toast.success(t('sync.yomoni.synced', { count: response.data.contracts }))
        await Promise.all(ACCOUNT_VIEWS.map(queryKey => cache.invalidateQueries({ queryKey })))
      }
    } catch (err) {
      setError(extractErrorMessage(err, t('common.error')))
    } finally {
      await status.refetch()
      setBusy(false)
    }
  }

  if (status.isPending) return <p>{t('common.loading')}</p>
  if (status.isError) return <Button onClick={() => void status.refetch()}>{t('common.retry')}</Button>
  const needsLogin = !status.data.connected || status.data.status === 'REAUTH_REQUIRED'
  return (
    <div className="mx-auto max-w-lg space-y-4">
      <p className="text-sm text-muted-foreground">{t('sync.yomoni.scope')}</p>
      {status.data.status === 'REAUTH_REQUIRED' && <p role="status">{t('sync.yomoni.reauth')}</p>}
      {needsLogin && (
        <form className="space-y-3" onSubmit={event => {
          event.preventDefault()
          void run('connect', event.currentTarget)
        }}>
          <Label htmlFor="yomoni-username">{t('auth.username')}</Label>
          <Input id="yomoni-username" name="username" type="email" autoComplete="username" required />
          <Label htmlFor="yomoni-password">{t('auth.password')}</Label>
          <Input id="yomoni-password" name="password" type="password" autoComplete="current-password" required />
          <Button type="submit" disabled={busy}>{t('auth.loginButton')}</Button>
        </form>
      )}
      {status.data.connected && (
        <div className="flex flex-wrap gap-2">
          {!needsLogin && <Button disabled={busy} onClick={() => void run('sync')}>{t('nav.sync')}</Button>}
          <Button variant="outline" disabled={busy} onClick={() => setConfirm(true)}>{t('sync.yomoni.disconnect')}</Button>
        </div>
      )}
      {error && !confirm && <p role="alert">{error}</p>}
      <ConfirmDialog open={confirm} onOpenChange={setConfirm} title={t('sync.yomoni.disconnect')}
        description={t('sync.yomoni.forget')} onConfirm={() => void run('disconnect')} loading={busy} error={error} />
    </div>
  )
}
