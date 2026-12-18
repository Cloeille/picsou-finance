import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { DeviceMobile, Monitor, SignOut } from '@phosphor-icons/react'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import {
  useSessions,
  useRevokeSession,
  useRevokeAllSessionsExceptCurrent,
} from '@/features/mfa/hooks'
import type { SessionItem } from '@/features/mfa/api'
import { formatApiError } from '@/lib/errors'
import { formatDateTime } from '@/lib/utils'
import { ActionRow } from './ActionRow'

/**
 * The devices that stay signed in ("Remember me"), this one first as the server sends them, each
 * with a way to sign it out, and, once there are two others or more, all of them at once behind a
 * confirmation.
 */
export function SessionsList() {
  const { t } = useTranslation()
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

  if (isLoading) return <Skeleton height={64} />

  if (!Array.isArray(sessions) || sessions.length === 0) {
    return <Text type="supporting" color="secondary">{t('settings.sessionsEmpty')}</Text>
  }

  const otherCount = sessions.filter(s => !s.current).length

  return (
    <div className="flex flex-col gap-4">
      <div className="@container divide-y divide-border">
        {sessions.map(s => (
          <SessionRow
            key={s.id}
            session={s}
            onRevoke={() => revoke.mutate(s.id)}
            busy={revoke.isPending && revoke.variables === s.id}
          />
        ))}
      </div>

      {/* With one other device its own button does the same: the bulk one waits for two. */}
      {otherCount > 1 && (
        <div className="flex border-t border-border pt-4 sm:justify-end [&>*]:w-full sm:[&>*]:w-auto">
          <Button
            label={t('settings.sessionsRevokeAllOthers')}
            variant="secondary"
            size="sm"
            isLoading={revokeOthers.isPending}
            onClick={() => {
              setRevokeAllError(null)
              setConfirmRevokeAll(true)
            }}
            className="picsou-touch-hit"
          />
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
  onRevoke,
  busy,
}: {
  session: SessionItem
  onRevoke: () => void
  busy: boolean
}) {
  const { t } = useTranslation()
  const name = prettyUserAgent(session.userAgent, t('settings.sessionsBrowser')) || t('settings.sessionsUnknownDevice')
  // The member's date format, as the sign-in methods above write theirs.
  const lastUsed = `${t('common.labelColon', { label: t('settings.sessionsLastUsed') })} ${formatDateTime(session.lastUsedAt)}`

  return (
    <ActionRow
      icon={isProbablyMobile(session.userAgent) ? DeviceMobile : Monitor}
      label={
        <span className="flex flex-wrap items-center gap-2">
          <span className="break-words">{name}</span>
          {session.current && <Badge variant="neutral" label={t('settings.sessionsCurrent')} />}
          {session.trustedFor2fa && <Badge variant="success" label={t('settings.sessionsTrusted')} />}
        </span>
      }
      // When it was last used, then where from, one a line: joined by « · », they read as one run.
      description={
        <span className="flex flex-col">
          <span>{lastUsed}</span>
          {session.ipPrefix && <span className="font-mono">{session.ipPrefix}*</span>}
        </span>
      }
    >
      {/* This device signs out from the account menu, as everywhere else. */}
      {!session.current && (
        <Button
          label={t('settings.sessionsRevoke')}
          icon={<Icon icon={SignOut} />}
          variant="secondary"
          size="sm"
          isLoading={busy}
          // Several rows carry the same button: its name says which device it signs out.
          aria-label={t('settings.sessionsRevokeDevice', { device: name })}
          onClick={onRevoke}
          className="picsou-touch-hit"
        />
      )}
    </ActionRow>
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
  // The browsers of iOS name themselves apart (CriOS, FxiOS, EdgiOS) and all claim Safari.
  const browser =
    /Edg(e|A|iOS)?\//.test(ua) ? 'Edge' :
    /(Chrome|CriOS)\//.test(ua) && !/Chromium/.test(ua) ? 'Chrome' :
    /(Firefox|FxiOS)\//.test(ua) ? 'Firefox' :
    /Safari\//.test(ua) ? 'Safari' :
    unknownBrowser
  // Phones first: an iPhone says "like Mac OS X", and Android runs on Linux.
  const os =
    /iPhone|iPad|iPod/.test(ua) ? 'iOS' :
    /Android/.test(ua) ? 'Android' :
    /Windows/.test(ua) ? 'Windows' :
    /Mac OS X|Macintosh/.test(ua) ? 'macOS' :
    /Linux/.test(ua) ? 'Linux' :
    ''
  return os ? `${browser} · ${os}` : browser
}
