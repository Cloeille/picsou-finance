import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Plus, Trash, Copy, Check, HardDrives } from '@phosphor-icons/react'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { AlertBanner } from '@/components/shared/AlertBanner'
import { Input } from '@/components/ui/input'
import { DateInput } from '@/components/shared/DateInput'
import { Label } from '@/components/ui/label'
import { Badge } from '@/components/ui/badge'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { formatApiError } from '@/lib/errors'
import { cn, formatDate, formatTimeAgo } from '@/lib/utils'
import { useAccessKeys, useCreateAccessKey, useRevokeAccessKey } from '@/features/accessKeys/hooks'
import { READ_SCOPES, WRITE_SCOPES, scopeI18nKey } from '@/features/accessKeys/scopes'
import { keyStatus, type KeyStatus } from '@/features/accessKeys/status'
import type { AccessKeyCreated } from '@/features/accessKeys/api'
import { useAppStore } from '@/stores/app-store'
import { McpQuickConnect } from './McpQuickConnect'

const STATUS_BADGE: Record<KeyStatus, { variant: 'secondary' | 'outline' | 'destructive'; key: string }> = {
  active: { variant: 'secondary', key: 'statusActive' },
  expired: { variant: 'outline', key: 'statusExpired' },
  revoked: { variant: 'destructive', key: 'statusRevoked' },
}

// One accessible, checkbox-like toggle for a single scope. No native checkbox
// primitive exists in the design system, so we expose a button with the proper
// ARIA role/state instead of faking it with a styled div.
function ScopeToggle({
  scope,
  checked,
  onToggle,
}: {
  scope: string
  checked: boolean
  onToggle: () => void
}) {
  const { t } = useTranslation()
  const k = scopeI18nKey(scope)
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      onClick={onToggle}
      className={cn(
        'flex w-full flex-col items-start gap-0.5 rounded-lg border p-3 text-left transition-colors',
        checked ? 'border-primary bg-primary/5' : 'border-border hover:bg-muted',
      )}
    >
      <span className="flex items-center gap-2 text-sm font-medium">
        <span
          className={cn(
            'flex size-4 shrink-0 items-center justify-center rounded border',
            checked ? 'border-primary bg-primary text-primary-foreground' : 'border-muted-foreground/40',
          )}
          aria-hidden
        >
          {checked && <Check className="size-3" />}
        </span>
        {t(`accessKeys.scopes.${k}.label`)}
        <code className="text-xs font-normal text-muted-foreground">{scope}</code>
      </span>
      <span className="pl-6 text-xs text-muted-foreground">{t(`accessKeys.scopes.${k}.desc`)}</span>
    </button>
  )
}

export function AccessKeysSection() {
  const { t } = useTranslation()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const desktopLockEnabled = useAppStore((s) => s.desktopLockEnabled)
  const { data: keys, isLoading } = useAccessKeys()
  const createKey = useCreateAccessKey()
  const revokeKey = useRevokeAccessKey()

  const [createOpen, setCreateOpen] = useState(false)
  const [name, setName] = useState('')
  const [selectedScopes, setSelectedScopes] = useState<string[]>([])
  const [expiresAt, setExpiresAt] = useState('')
  const [created, setCreated] = useState<AccessKeyCreated | null>(null)
  const [secretCopied, setSecretCopied] = useState(false)
  const [endpointCopied, setEndpointCopied] = useState(false)
  const [revokingId, setRevokingId] = useState<number | null>(null)
  const copyTimersRef = useRef<{
    secret?: ReturnType<typeof setTimeout>
    endpoint?: ReturnType<typeof setTimeout>
  }>({})

  useEffect(() => {
    const timers = copyTimersRef.current
    return () => {
      if (timers.secret) clearTimeout(timers.secret)
      if (timers.endpoint) clearTimeout(timers.endpoint)
    }
  }, [])

  const endpoint = `${window.location.origin}/mcp`

  // Earliest selectable expiry is tomorrow, so a date picked at UTC-midnight is
  // always strictly in the future and passes the backend's @Future check.
  const minExpiry = useMemo(() => {
    const d = new Date()
    d.setDate(d.getDate() + 1)
    return d.toISOString().slice(0, 10)
  }, [])

  function openCreate() {
    setName('')
    setSelectedScopes([])
    setExpiresAt('')
    setCreated(null)
    createKey.reset()
    setCreateOpen(true)
  }

  function toggleScope(scope: string) {
    setSelectedScopes((prev) =>
      prev.includes(scope) ? prev.filter((s) => s !== scope) : [...prev, scope],
    )
  }

  function handleCreate() {
    const trimmed = name.trim()
    if (!trimmed || selectedScopes.length === 0) return
    createKey.mutate(
      {
        name: trimmed,
        scopes: selectedScopes,
        expiresAt: expiresAt ? new Date(expiresAt).toISOString() : null,
      },
      {
        onSuccess: (result) => {
          setCreateOpen(false)
          setSecretCopied(false)
          setCreated(result)
        },
      },
    )
  }

  async function handleCopy(
    text: string,
    setFlag: (v: boolean) => void,
    timerKey: 'secret' | 'endpoint',
  ) {
    try {
      await navigator.clipboard.writeText(text)
      setFlag(true)
      const prev = copyTimersRef.current[timerKey]
      if (prev) clearTimeout(prev)
      copyTimersRef.current[timerKey] = setTimeout(() => {
        setFlag(false)
        delete copyTimersRef.current[timerKey]
      }, 1500)
    } catch {
      /* clipboard may be unavailable over plain HTTP; the user can select-copy */
    }
  }

  function closeSecretDialog() {
    setCreated(null)
    setSecretCopied(false)
    if (copyTimersRef.current.secret) {
      clearTimeout(copyTimersRef.current.secret)
      delete copyTimersRef.current.secret
    }
  }

  function handleRevoke() {
    if (revokingId == null) return
    revokeKey.mutate(revokingId, { onSuccess: () => setRevokingId(null) })
  }

  const canSubmit = !!name.trim() && selectedScopes.length > 0 && !createKey.isPending

  return (
    <div className="space-y-5">
      {/* Create -------------------------------------------------------------- */}
      <div className="flex justify-end">
        <Button onClick={openCreate} className="w-full sm:w-auto">
          <Plus className="size-4" />
          {t('accessKeys.newKey')}
        </Button>
      </div>

      {/* List ---------------------------------------------------------------- */}
      {isLoading ? (
        <p className="text-sm text-muted-foreground">{t('accessKeys.loading')}</p>
      ) : !Array.isArray(keys) || keys.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('accessKeys.empty')}</p>
      ) : (
        <ul className="divide-y rounded-lg border">
          {keys.map((k) => {
            const status = keyStatus(k)
            const badge = STATUS_BADGE[status]
            return (
              <li
                key={k.id}
                className="flex flex-col gap-3 p-3 sm:flex-row sm:items-start sm:justify-between"
              >
                <div className="min-w-0 space-y-1.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-medium truncate">{k.name}</span>
                    <Badge variant={badge.variant}>{t(`accessKeys.${badge.key}`)}</Badge>
                    <code className="font-mono text-xs text-muted-foreground">{k.keyPrefix}…</code>
                  </div>
                  <div className="flex flex-wrap gap-1">
                    {k.scopes.map((s) => (
                      <Badge key={s} variant="secondary" className="text-xs">
                        {s}
                      </Badge>
                    ))}
                  </div>
                  <p className="text-sm text-muted-foreground">
                    {k.lastUsedAt
                      ? t('accessKeys.lastUsed', { value: formatTimeAgo(k.lastUsedAt) })
                      : t('accessKeys.lastUsedNever')}
                    <span className="mx-2">·</span>
                    {k.expiresAt
                      ? t('accessKeys.expires', { value: formatDate(k.expiresAt) })
                      : t('accessKeys.expiresNever')}
                  </p>
                </div>
                {status !== 'revoked' && (
                  <Button
                    variant="ghost"
                    size="sm"
                    className="shrink-0 text-destructive hover:text-destructive"
                    onClick={() => setRevokingId(k.id)}
                  >
                    <Trash className="size-3.5" />
                    {t('accessKeys.revoke')}
                  </Button>
                )}
              </li>
            )
          })}
        </ul>
      )}

      {/* Connect your MCP client -------------------------------------------- */}
      <div className="space-y-4 rounded-xl border bg-muted/40 p-4">
        <div className="flex items-center gap-2 text-base font-medium">
          <HardDrives className="size-4 text-muted-foreground" />
          {t('accessKeys.connectTitle')}
        </div>
        {desktopMode && !desktopLockEnabled && (
          <div
            role="status"
            className="rounded-lg bg-background p-3 text-sm leading-relaxed text-muted-foreground ring-1 ring-foreground/10"
          >
            {t('desktop.oauthLogin.apiTabNote')}
          </div>
        )}

        <p className="text-sm text-muted-foreground">{t('accessKeys.connectIntro')}</p>

        <div className="space-y-2">
          <Label className="text-muted-foreground">{t('accessKeys.connectEndpointLabel')}</Label>
          <div className="flex flex-col gap-2 sm:flex-row sm:items-center">
            <code className="flex min-h-10 flex-1 items-center break-all rounded-xl bg-background px-4 py-2 font-mono text-sm">
              {endpoint}
            </code>
            <Button
              variant="outline"
              className="w-full shrink-0 sm:w-auto sm:min-w-36"
              onClick={() => handleCopy(endpoint, setEndpointCopied, 'endpoint')}
            >
              {endpointCopied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
              {endpointCopied ? t('accessKeys.copied') : t('accessKeys.copy')}
            </Button>
          </div>
        </div>

        <McpQuickConnect endpoint={endpoint} />

      </div>

      {/* Create dialog ------------------------------------------------------ */}
      <Dialog open={createOpen} onOpenChange={(o) => { if (!o) setCreateOpen(false) }}>
        <DialogContent size="lg" className="flex flex-col gap-0 overflow-hidden p-0 text-sm">
          <DialogHeader className="shrink-0 px-5 pt-5 pr-14">
            <DialogTitle>{t('accessKeys.createTitle')}</DialogTitle>
            <DialogDescription>{t('accessKeys.createDescription')}</DialogDescription>
          </DialogHeader>
          <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
            <div className="space-y-4">
              <div className="space-y-1.5">
                <Label htmlFor="ak-name">{t('accessKeys.nameLabel')}</Label>
                <Input
                  id="ak-name"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder={t('accessKeys.namePlaceholder')}
                  maxLength={100}
                  autoFocus
                />
              </div>

              <div className="space-y-2">
                <Label>{t('accessKeys.permissionsLabel')}</Label>
                <p className="text-sm font-medium text-muted-foreground">{t('accessKeys.groupRead')}</p>
                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  {READ_SCOPES.map((s) => (
                    <ScopeToggle
                      key={s}
                      scope={s}
                      checked={selectedScopes.includes(s)}
                      onToggle={() => toggleScope(s)}
                    />
                  ))}
                </div>
                <p className="pt-1 text-sm font-medium text-muted-foreground">{t('accessKeys.groupWrite')}</p>
                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  {WRITE_SCOPES.map((s) => (
                    <ScopeToggle
                      key={s}
                      scope={s}
                      checked={selectedScopes.includes(s)}
                      onToggle={() => toggleScope(s)}
                    />
                  ))}
                </div>
                {selectedScopes.length === 0 && (
                  <p className="text-sm text-muted-foreground">{t('accessKeys.selectScopeHint')}</p>
                )}
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="ak-expiry">{t('accessKeys.expiryLabel')}</Label>
                <DateInput
                  id="ak-expiry"
                  min={minExpiry}
                  value={expiresAt}
                  onChange={setExpiresAt}
                  className="w-full sm:w-48"
                />
                <p className="text-sm text-muted-foreground">{t('accessKeys.expiryHint')}</p>
              </div>

              {createKey.isError && (
                <AlertBanner variant="bordered" role="alert">
                  {formatApiError(createKey.error, t, 'accessKeys.error')}
                </AlertBanner>
              )}
            </div>
          </div>
          <DialogFooter className="shrink-0 px-5 pb-5">
            <Button variant="outline" onClick={() => setCreateOpen(false)} disabled={createKey.isPending}>
              {t('accessKeys.cancel')}
            </Button>
            <Button onClick={handleCreate} disabled={!canSubmit}>
              {createKey.isPending ? t('accessKeys.creating') : t('accessKeys.create')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* One-time secret reveal dialog -------------------------------------- */}
      <Dialog
        open={created !== null}
        onOpenChange={(o) => {
          if (!o) closeSecretDialog()
        }}
      >
        <DialogContent size="lg" className="flex flex-col gap-0 overflow-hidden p-0 text-sm">
          {created && (
            <>
              <DialogHeader className="shrink-0 px-5 pt-5 pr-14">
                <DialogTitle>{t('accessKeys.secretTitle')}</DialogTitle>
                <DialogDescription>{t('accessKeys.secretWarning')}</DialogDescription>
              </DialogHeader>
              <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">
                <div className="space-y-2 rounded-xl border border-border bg-muted/40 p-3">
                  <div className="flex flex-col gap-2 sm:flex-row sm:items-center">
                    <code className="flex min-h-10 flex-1 items-center break-all rounded-xl bg-background px-4 py-2 font-mono text-sm">
                      {created.secret}
                    </code>
                    <Button
                      variant="outline"
                      className="w-full shrink-0 sm:w-auto sm:min-w-36"
                      onClick={() => handleCopy(created.secret, setSecretCopied, 'secret')}
                    >
                      {secretCopied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
                      {secretCopied ? t('accessKeys.copied') : t('accessKeys.copy')}
                    </Button>
                  </div>
                </div>

                <div className="space-y-2 rounded-xl border border-border bg-muted/40 p-4">
                  <p className="text-sm font-semibold text-foreground">{t('accessKeys.connectQuickTitle')}</p>
                  <McpQuickConnect endpoint={endpoint} token={created.secret} showTokenStatusHint />
                </div>
              </div>
              <DialogFooter className="shrink-0 px-5 pb-5">
                <Button onClick={closeSecretDialog}>{t('accessKeys.done')}</Button>
              </DialogFooter>
            </>
          )}
        </DialogContent>
      </Dialog>

      {/* Revoke confirm ------------------------------------------------------ */}
      <ConfirmDialog
        open={revokingId !== null}
        onOpenChange={(o) => { if (!o) { setRevokingId(null); revokeKey.reset() } }}
        title={t('accessKeys.revokeTitle')}
        description={t('accessKeys.revokeDescription')}
        confirmLabel={t('accessKeys.revoke')}
        onConfirm={handleRevoke}
        loading={revokeKey.isPending}
        error={revokeKey.isError ? formatApiError(revokeKey.error, t) : undefined}
        variant="destructive"
      />
    </div>
  )
}
