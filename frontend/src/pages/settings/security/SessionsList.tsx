import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { CircleNotch, Trash, DeviceMobile, Monitor, ShieldCheck } from '@phosphor-icons/react'
import {
  useSessions,
  useRevokeSession,
  useRevokeAllSessionsExceptCurrent,
} from '@/features/mfa/hooks'
import type { SessionItem } from '@/features/mfa/api'
import { formatApiError } from '@/lib/errors'
import { resolveLocale } from '@/i18n/locales'

export function SessionsList() {
  const { t, i18n } = useTranslation()
  const { data: sessions, isLoading } = useSessions()
  const revoke = useRevokeSession()
  const revokeOthers = useRevokeAllSessionsExceptCurrent()
  const [confirmRevokeAll, setConfirmRevokeAll] = useState(false)
  const [revokeAllError, setRevokeAllError] = useState<string | null>(null)

  async function handleConfirmRevokeOthers() {
    setRevokeAllError(null)
    try {
      await revokeOthers.mutateAsync()
      setConfirmRevokeAll(false)
    } catch (err) {
      setRevokeAllError(formatApiError(err, t))
    }
  }

  if (isLoading) {
    return (
      <div className="flex justify-center py-4">
        <CircleNotch size={20} className="animate-spin text-muted-foreground" />
      </div>
    )
  }

  if (!Array.isArray(sessions) || sessions.length === 0) {
    return (
      <p className="text-sm text-muted-foreground py-2">{t('settings.sessionsEmpty')}</p>
    )
  }

  const otherCount = sessions.filter(s => !s.current).length

  return (
    <div className="space-y-3">
      <ul className="divide-y rounded-lg border">
        {sessions.map(s => (
          <SessionRow
            key={s.id}
            session={s}
            locale={resolveLocale(i18n.language).intlLocale}
            onRevoke={() => revoke.mutate(s.id)}
            disabled={revoke.isPending && revoke.variables === s.id}
          />
        ))}
      </ul>

      {otherCount > 0 && (
        <div className="flex justify-end">
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              setRevokeAllError(null)
              setConfirmRevokeAll(true)
            }}
            disabled={revokeOthers.isPending}
          >
            {revokeOthers.isPending && <CircleNotch size={14} className="animate-spin" aria-hidden="true" />}
            {t('settings.sessionsRevokeAllOthers')}
          </Button>
        </div>
      )}

      <ConfirmDialog
        open={confirmRevokeAll}
        onOpenChange={(open) => {
          if (!open && revokeOthers.isPending) return
          setConfirmRevokeAll(open)
          if (!open) setRevokeAllError(null)
        }}
        title={t('settings.sessionsRevokeAllOthersTitle')}
        description={t('settings.sessionsRevokeAllOthersDesc')}
        confirmLabel={t('settings.sessionsRevokeAllOthers')}
        variant="destructive"
        loading={revokeOthers.isPending}
        error={revokeAllError ?? undefined}
        onConfirm={() => void handleConfirmRevokeOthers()}
      />
    </div>
  )
}

function SessionRow({
  session,
  locale,
  onRevoke,
  disabled,
}: {
  session: SessionItem
  locale: string
  onRevoke: () => void
  disabled: boolean
}) {
  const { t } = useTranslation()
  const isMobile = isProbablyMobile(session.userAgent)
  const Icon = isMobile ? DeviceMobile : Monitor

  return (
    <li className="flex flex-col sm:flex-row sm:items-center gap-2 sm:gap-3 p-3">
      <Icon className="size-5 text-muted-foreground shrink-0 hidden sm:block" />
      <div className="flex-1 min-w-0 space-y-0.5">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm font-medium truncate">
            {prettyUserAgent(session.userAgent, t('settings.sessionsBrowser')) || t('settings.sessionsUnknownDevice')}
          </span>
          {session.current && (
            <span className="inline-flex items-center rounded-md bg-secondary px-2 py-0.5 text-xs font-medium text-secondary-foreground">
              {t('settings.sessionsCurrent')}
            </span>
          )}
          {session.trustedFor2fa && (
            <span className="inline-flex items-center gap-1 rounded-md bg-emerald-500/10 px-2 py-0.5 text-xs font-medium text-emerald-700 dark:text-emerald-400">
              <ShieldCheck className="size-3" />
              {t('settings.sessionsTrusted')}
            </span>
          )}
        </div>
        <p className="text-sm text-muted-foreground">
          {session.ipPrefix && <span className="font-mono">{session.ipPrefix}*</span>}
          {session.ipPrefix && ' · '}
          {t('common.labelColon', { label: t('settings.sessionsLastUsed') })} {formatDate(session.lastUsedAt, locale)}
        </p>
      </div>
      {!session.current && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={onRevoke}
          disabled={disabled}
          className="self-end sm:self-auto"
        >
          {disabled ? (
            <CircleNotch size={14} className="animate-spin" aria-hidden="true" />
          ) : (
            <Trash size={14} aria-hidden="true" />
          )}
          {t('settings.sessionsRevoke')}
        </Button>
      )}
    </li>
  )
}

// ─── helpers ───────────────────────────────────────────────────────────

function isProbablyMobile(ua: string | null): boolean {
  if (!ua) return false
  return /Mobile|Android|iPhone|iPad/i.test(ua)
}

/**
 * Best-effort short label from a User-Agent string. Real UA parsing is a deep
 * rabbit hole — we extract just enough for "is this my phone or my laptop?"
 * recognition. The full UA is intentionally not shown (noisy + low value).
 */
function prettyUserAgent(ua: string | null, unknownBrowser: string): string {
  if (!ua) return ''
  const browser =
    /Edg\//.test(ua) ? 'Edge' :
    /Chrome\//.test(ua) && !/Chromium/.test(ua) ? 'Chrome' :
    /Firefox\//.test(ua) ? 'Firefox' :
    /Safari\//.test(ua) && !/Chrome\//.test(ua) ? 'Safari' :
    unknownBrowser
  const os =
    /Windows/.test(ua) ? 'Windows' :
    /Mac OS X|Macintosh/.test(ua) ? 'macOS' :
    /Android/.test(ua) ? 'Android' :
    /iPhone|iPad|iOS/.test(ua) ? 'iOS' :
    /Linux/.test(ua) ? 'Linux' :
    ''
  return os ? `${browser} · ${os}` : browser
}

function formatDate(iso: string, locale: string): string {
  try {
    return new Date(iso).toLocaleString(locale, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    })
  } catch {
    return iso
  }
}
