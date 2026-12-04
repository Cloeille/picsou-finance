import { useEffect, useRef, useState } from 'react'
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
import { Label } from '@/components/ui/label'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Badge } from '@/components/ui/badge'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { formatApiError } from '@/lib/errors'
import { cn, formatDate, formatTimeAgo } from '@/lib/utils'
import { useAccessKeys, useCreateAccessKey, useRevokeAccessKey } from '@/features/accessKeys/hooks'
import { ALL_SCOPES, READ_SCOPES, WRITE_SCOPES, scopeI18nKey } from '@/features/accessKeys/scopes'
import { keyStatus, type KeyStatus } from '@/features/accessKeys/status'
import type { AccessKeyCreated } from '@/features/accessKeys/api'
import { useAppStore } from '@/stores/app-store'
import { McpQuickConnect } from './McpQuickConnect'

const STATUS_BADGE: Record<KeyStatus, { variant: 'secondary' | 'outline' | 'destructive'; key: string }> = {
  active: { variant: 'secondary', key: 'statusActive' },
  expired: { variant: 'outline', key: 'statusExpired' },
  revoked: { variant: 'destructive', key: 'statusRevoked' },
}

const EXPIRY_PRESET_DAYS = [7, 30, 60, 90] as const
type ExpiryPreset = `${(typeof EXPIRY_PRESET_DAYS)[number]}` | 'never'
const DEFAULT_EXPIRY_PRESET: ExpiryPreset = '90'
const MS_PER_DAY = 24 * 60 * 60 * 1000

function resolveExpiryIso(preset: ExpiryPreset, nowMs = Date.now()): string | null {
  if (preset === 'never') return null
  return new Date(nowMs + Number(preset) * MS_PER_DAY).toISOString()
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
        'flex h-full w-full items-start gap-3 rounded-xl border p-3.5 text-left transition-colors cursor-pointer',
        checked ? 'border-primary bg-primary/5' : 'border-border hover:bg-muted/50',
      )}
    >
      <span
        className={cn(
          'mt-0.5 flex size-4 shrink-0 items-center justify-center rounded border',
          checked ? 'border-primary bg-primary text-primary-foreground' : 'border-muted-foreground/40',
        )}
        aria-hidden
      >
        {checked && <Check className="size-3" />}
      </span>
      <span className="min-w-0 flex-1 space-y-1">
        <span className="block text-sm font-medium leading-snug text-foreground">
          {t(`accessKeys.scopes.${k}.label`)}
        </span>
        <span className="block text-xs leading-relaxed text-muted-foreground">
          {t(`accessKeys.scopes.${k}.desc`)}
        </span>
      </span>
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
  const [expiryPreset, setExpiryPreset] = useState<ExpiryPreset>(DEFAULT_EXPIRY_PRESET)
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

  function openCreate() {
    setName('')
    setSelectedScopes([])
    setExpiryPreset(DEFAULT_EXPIRY_PRESET)
    setCreated(null)
    createKey.reset()
    setCreateOpen(true)
  }

  function toggleScope(scope: string) {
    setSelectedScopes((prev) =>
      prev.includes(scope) ? prev.filter((s) => s !== scope) : [...prev, scope],
    )
  }

  function toggleGroup(groupScopes: readonly string[]) {
    setSelectedScopes((prev) => {
      const allSelected = groupScopes.every((s) => prev.includes(s))
      if (allSelected) {
        return prev.filter((s) => !groupScopes.includes(s))
      }
      const next = new Set(prev)
      for (const s of groupScopes) next.add(s)
      return Array.from(next)
    })
  }

  function handleCreate() {
    const trimmed = name.trim()
    if (!trimmed || selectedScopes.length === 0) return
    createKey.mutate(
      {
        name: trimmed,
        scopes: selectedScopes,
        expiresAt: resolveExpiryIso(expiryPreset),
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
  const selectedReadCount = READ_SCOPES.filter((s) => selectedScopes.includes(s)).length
  const selectedWriteCount = WRITE_SCOPES.filter((s) => selectedScopes.includes(s)).length
  const allReadSelected = selectedReadCount === READ_SCOPES.length
  const allWriteSelected = selectedWriteCount === WRITE_SCOPES.length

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
          <DialogHeader className="shrink-0 border-b border-border/60 px-6 pt-5 pb-4 pr-14">
            <DialogTitle>{t('accessKeys.createTitle')}</DialogTitle>
            <DialogDescription>{t('accessKeys.createDescription')}</DialogDescription>
          </DialogHeader>
          <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-6 py-5">
            <div className="space-y-6">
              <div className="grid grid-cols-1 items-end gap-4 sm:grid-cols-[minmax(0,1fr)_12rem]">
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

                <div className="space-y-1.5">
                  <Label htmlFor="ak-expiry">{t('accessKeys.expiryLabel')}</Label>
                  <Select value={expiryPreset} onValueChange={(v) => setExpiryPreset(v as ExpiryPreset)}>
                    <SelectTrigger id="ak-expiry" className="w-full">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      {EXPIRY_PRESET_DAYS.map((days) => (
                        <SelectItem key={days} value={String(days)}>
                          {t('accessKeys.expiryDays', { count: days })}
                        </SelectItem>
                      ))}
                      <SelectItem value="never">{t('accessKeys.expiryNever')}</SelectItem>
                    </SelectContent>
                  </Select>
                </div>
              </div>

              <div className="space-y-4">
                <div className="flex items-center justify-between gap-2">
                  <Label>{t('accessKeys.permissionsLabel')}</Label>
                  <Badge variant="secondary" className="tabular-nums">
                    {selectedScopes.length}/{ALL_SCOPES.length}
                  </Badge>
                </div>

                <div role="group" aria-labelledby="ak-group-read" className="space-y-2.5">
                  <div className="flex items-center justify-between gap-2">
                    <p id="ak-group-read" className="text-sm font-semibold text-foreground">
                      {t('accessKeys.groupRead')}{' '}
                      <span className="text-xs font-normal text-muted-foreground tabular-nums">
                        ({selectedReadCount}/{READ_SCOPES.length})
                      </span>
                    </p>
                    <Button
                      type="button"
                      variant="ghost"
                      size="xs"
                      aria-describedby="ak-group-read"
                      className="text-muted-foreground hover:text-foreground"
                      onClick={() => toggleGroup(READ_SCOPES)}
                    >
                      {allReadSelected ? t('accessKeys.selectNone') : t('accessKeys.selectAll')}
                    </Button>
                  </div>
                  <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                    {READ_SCOPES.map((s) => (
                      <ScopeToggle
                        key={s}
                        scope={s}
                        checked={selectedScopes.includes(s)}
                        onToggle={() => toggleScope(s)}
                      />
                    ))}
                  </div>
                </div>

                <div role="group" aria-labelledby="ak-group-write" className="space-y-2.5 pt-1">
                  <div className="flex items-center justify-between gap-2">
                    <p id="ak-group-write" className="text-sm font-semibold text-foreground">
                      {t('accessKeys.groupWrite')}{' '}
                      <span className="text-xs font-normal text-muted-foreground tabular-nums">
                        ({selectedWriteCount}/{WRITE_SCOPES.length})
                      </span>
                    </p>
                    <Button
                      type="button"
                      variant="ghost"
                      size="xs"
                      aria-describedby="ak-group-write"
                      className="text-muted-foreground hover:text-foreground"
                      onClick={() => toggleGroup(WRITE_SCOPES)}
                    >
                      {allWriteSelected ? t('accessKeys.selectNone') : t('accessKeys.selectAll')}
                    </Button>
                  </div>
                  <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                    {WRITE_SCOPES.map((s) => (
                      <ScopeToggle
                        key={s}
                        scope={s}
                        checked={selectedScopes.includes(s)}
                        onToggle={() => toggleScope(s)}
                      />
                    ))}
                  </div>
                </div>
              </div>

              {createKey.isError && (
                <AlertBanner variant="bordered" role="alert">
                  {formatApiError(createKey.error, t, 'accessKeys.error')}
                </AlertBanner>
              )}
            </div>
          </div>
          <DialogFooter className="shrink-0 flex-col border-t border-border/60 px-6 py-4 sm:flex-row sm:items-center sm:justify-between">
            {selectedScopes.length === 0 && (
              <p className="text-xs text-muted-foreground">{t('accessKeys.selectScopeHint')}</p>
            )}
            <div className="flex flex-col-reverse gap-2 sm:ml-auto sm:flex-row">
              <Button variant="outline" onClick={() => setCreateOpen(false)} disabled={createKey.isPending}>
                {t('accessKeys.cancel')}
              </Button>
              <Button onClick={handleCreate} disabled={!canSubmit}>
                {createKey.isPending ? t('accessKeys.creating') : t('accessKeys.create')}
              </Button>
            </div>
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
