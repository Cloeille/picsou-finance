import { useEffect, useRef, useState } from "react"
import { User } from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { Badge } from "@/components/ui/badge"
import { Card, CardContent } from "@/components/ui/card"
import { ConnectorField, ConnectorSessionActions, ConnectorSubmit } from "./ConnectorControls"
import { ConfirmDialog } from "@/components/shared/ConfirmDialog"
import { ConnectorErrorCard } from "./ConnectorDiagnostic"
import {
  useClearDegiroSession,
  useCompleteDegiroAuth,
  useDegiroSessionStatus,
  useInitiateDegiroAuth,
  useSyncDegiro,
} from "@/features/sync/hooks"
import { useConnectorError } from "@/features/sync/use-connector-error"
import { extractTypedErrorCode } from "@/lib/connector-report"
import { extractErrorMessage, getErrorDetail, getErrorStatus } from "@/lib/errors"
import { formatDate } from "@/lib/utils"

type AuthState = "IDLE" | "AWAITING_TOTP" | "ERROR"

interface DegiroPanelProps {
  onConnected?: () => void
}

export function DegiroPanel({ onConnected }: DegiroPanelProps = {}) {
  const { t } = useTranslation()
  const [authState, setAuthState] = useState<AuthState>("IDLE")
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  const [username, setUsername] = useState("")
  const [password, setPassword] = useState("")
  const [totpCode, setTotpCode] = useState("")
  const [processId, setProcessId] = useState<string | null>(null)
  const { error, errorCode, setError } = useConnectorError()
  const notifyConnectedOnSuccess = useRef(false)

  const status = useDegiroSessionStatus()
  const initiate = useInitiateDegiroAuth()
  const complete = useCompleteDegiroAuth()
  const sync = useSyncDegiro()
  const logout = useClearDegiroSession()

  const formatError = (value: unknown) => {
    const httpStatus = getErrorStatus(value)
    if (httpStatus === 429) return t("sync.degiro.errors.tooManyAttempts")
    if (httpStatus === 401) return t("sync.degiro.errors.invalidCredentials")
    const detail = (getErrorDetail(value) ?? "").toLowerCase()
    if (detail.includes("expired") || detail.includes("reconnect"))
      return t("sync.degiro.errors.sessionExpired")
    if (detail.includes("totp") || detail.includes("code"))
      return t("sync.degiro.errors.invalidTotpCode")
    if (httpStatus && httpStatus >= 500) return t("sync.degiro.errors.serverError")
    return extractErrorMessage(value, t("sync.degiro.errors.serverError"))
  }

  const connected = status.data?.isActive === true
  const needsReauth = status.data?.status === "REAUTH_REQUIRED"
  if (confirmingDisconnect && (!connected || needsReauth) && !logout.isPending) {
    setConfirmingDisconnect(false)
  }
  const statusError = status.isError ? formatError(status.error) : null
  const visibleError = error ?? statusError
  const visibleErrorCode = error
    ? errorCode
    : statusError
      ? extractTypedErrorCode(status.error)
      : null

  // Depends on `connected`, not just `onConnected`: the ref is flipped inside a
  // mutation callback, so without a dep that actually changes when the session
  // goes live this effect never re-runs and the host modal never closes.
  useEffect(() => {
    if (!connected || !notifyConnectedOnSuccess.current) return
    notifyConnectedOnSuccess.current = false
    onConnected?.()
  }, [onConnected, connected])

  if (status.isLoading) {
    return <p className="text-sm text-muted-foreground">{t("common.loading")}</p>
  }

  return (
    <div className="space-y-6">
      <Card size="sm">
        <CardContent>
          <div className="flex flex-wrap items-center gap-3">
            {connected ? (
              <Badge className="bg-emerald-500/10 text-emerald-700 dark:text-emerald-400">
                {t("sync.degiro.sessionActive")}
              </Badge>
            ) : needsReauth ? (
              <Badge variant="secondary">
                {t("sync.degiro.reauthRequired")}
              </Badge>
            ) : (
              <Badge variant="outline">{t("sync.degiro.noSession")}</Badge>
            )}
            {status.data?.lastSyncedAt && (
              <span className="text-sm text-muted-foreground">
                {t("sync.degiro.lastSyncedAt")} {formatDate(status.data.lastSyncedAt)}
              </span>
            )}
          </div>
          <p className="mt-2 text-sm text-muted-foreground">{t("sync.degiro.scope")}</p>
        </CardContent>
      </Card>

      {visibleError && (
        <ConnectorErrorCard
          message={visibleError}
          code={visibleErrorCode}
          connectorId="degiro"
          onRetry={() => {
            setError(null)
            setAuthState("IDLE")
            setProcessId(null)
            setTotpCode("")
            if (statusError) void status.refetch()
          }}
        />
      )}

      {connected && !needsReauth && (
        <ConnectorSessionActions
          translationPrefix="sync.degiro"
          syncing={sync.isPending}
          disconnecting={logout.isPending}
          onSync={() => {
            setError(null)
            sync.mutate(undefined, {
              onError: (value) => setError(formatError(value), extractTypedErrorCode(value)),
            })
          }}
          onDisconnect={() => setConfirmingDisconnect(true)}
        />
      )}

      <ConfirmDialog
        open={confirmingDisconnect}
        onOpenChange={(open) => {
          if (!open && !logout.isPending) setConfirmingDisconnect(false)
        }}
        title={t("sync.degiro.clearSession")}
        description={t("sync.disconnectSessionConfirm")}
        confirmLabel={t("sync.degiro.clearSession")}
        variant="destructive"
        loading={logout.isPending}
        onConfirm={() => {
          setError(null)
          logout.mutate(undefined, {
            onSuccess: () => {
              setConfirmingDisconnect(false)
              setAuthState("IDLE")
              setProcessId(null)
              setTotpCode("")
            },
            onError: value => {
              setConfirmingDisconnect(false)
              setError(formatError(value), extractTypedErrorCode(value))
            },
          })
        }}
      />

      {(!connected || needsReauth) && authState !== "AWAITING_TOTP" && (
        <form
          className="space-y-4"
          onSubmit={event => {
            event.preventDefault()
            setError(null)
            initiate.mutate(
              { username, password },
              {
                onSuccess: result => {
                  setPassword("")
                  if (result.totpRequired) {
                    if (!result.processId) {
                      // Shouldn't happen — the adapter rejects a blank processId before
                      // reporting totpRequired. Guarded anyway: without it a malformed
                      // response strands the user on a TOTP prompt that can never submit.
                      setError(t("sync.degiro.errors.serverError"), "INTERNAL_ERROR")
                      setAuthState("ERROR")
                      return
                    }
                    setProcessId(result.processId)
                    setAuthState("AWAITING_TOTP")
                    return
                  }
                  notifyConnectedOnSuccess.current = true
                  setUsername("")
                  setAuthState("IDLE")
                  void status.refetch()
                },
                onError: value => {
                  setPassword("")
                  setError(formatError(value), extractTypedErrorCode(value))
                  setAuthState("ERROR")
                },
              },
            )
          }}
        >
          <Card size="sm">
            <CardContent className="space-y-4">
              <ConnectorField
                id="degiro-panel-username" kind="login" icon={User} label={t("sync.degiro.username")}
                value={username} onChange={setUsername}
              />
              <ConnectorField
                id="degiro-panel-password" kind="password" label={t("sync.degiro.password")}
                value={password} onChange={setPassword}
              />
              <ConnectorSubmit busy={initiate.isPending} label={t("sync.degiro.connect")} />
            </CardContent>
          </Card>
        </form>
      )}

      {authState === "AWAITING_TOTP" && (
        <form
          onSubmit={event => {
            event.preventDefault()
            if (!processId) return
            setError(null)
            complete.mutate(
              { processId, code: totpCode },
              {
                onSuccess: () => {
                  notifyConnectedOnSuccess.current = true
                  setAuthState("IDLE")
                  setUsername("")
                  setPassword("")
                  setProcessId(null)
                  setTotpCode("")
                },
                onError: value => {
                  setError(formatError(value), extractTypedErrorCode(value))
                  setAuthState("ERROR")
                  setProcessId(null)
                  setTotpCode("")
                },
              },
            )
          }}
        >
          <Card size="sm">
            <CardContent className="space-y-4">
              <p className="text-sm text-muted-foreground">{t("sync.degiro.totpPrompt")}</p>
              <ConnectorField
                id="degiro-panel-totp" kind="otp" label={t("sync.degiro.totpCode")}
                minLength={6} maxLength={6} value={totpCode} onChange={setTotpCode}
              />
              <ConnectorSubmit busy={complete.isPending} disabled={totpCode.length !== 6} label={t("sync.degiro.connect")} />
            </CardContent>
          </Card>
        </form>
      )}
    </div>
  )
}
