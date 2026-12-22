import { useEffect, useRef, useState } from "react"
import { DeviceMobile, User } from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { Text } from "@astryxdesign/core/Text"
import { ConnectorField, ConnectorNote, ConnectorSessionActions, ConnectorStatus, ConnectorSubmit, ConnectorWaiting } from "./ConnectorControls"
import { ConfirmDialog } from "@/components/shared/ConfirmDialog"
import { ConnectorErrorCard } from "./ConnectorDiagnostic"
import {
  useClearDegiroSession,
  useCompleteDegiroAuth,
  useDegiroSessionStatus,
  useInitiateDegiroAuth,
  useSyncDegiro,
} from "@/features/sync/hooks"
import { degiroApi } from "@/features/sync/api"
import { syncKeys } from "@/features/sync/keys"
import { useConnectorError } from "@/features/sync/use-connector-error"
import { isLostConfirmation, useLostConfirmation } from "@/features/sync/use-lost-confirmation"
import { extractTypedErrorCode } from "@/lib/connector-report"
import { extractErrorMessage, getErrorDetail, getErrorStatus } from "@/lib/errors"
import { formatDate } from "@/lib/utils"

type AuthState = "IDLE" | "AWAITING_TOTP" | "AWAITING_APPROVAL" | "ERROR"

/** How long the backend can still be waiting for the approval once its request was lost. */
const LOST_APPROVAL_WAIT_MS = 160_000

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
    if (detail.includes("degiro app")) return t("sync.degiro.errors.notApproved")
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

  const resetAuth = () => {
    setAuthState("IDLE")
    setProcessId(null)
    setTotpCode("")
  }

  const failAuth = (message: string, code: string | null) => {
    setError(message, code)
    setAuthState("ERROR")
    setProcessId(null)
    setTotpCode("")
  }

  const watchLostConfirmation = useLostConfirmation(authState === "AWAITING_APPROVAL")
  const watchLostApproval = () => watchLostConfirmation({
    readStatus: degiroApi.getStatusWithin,
    waitMs: LOST_APPROVAL_WAIT_MS,
    refreshes: [syncKeys.degiro()],
    onConnected: () => {
      resetAuth()
      setUsername("")
      // The session is stored before the first import ends, and the answer that says how it went is
      // lost: import again, so that the account is there, or its error shown, before the panel closes.
      sync.mutate(undefined, {
        onSuccess: () => onConnected?.(),
        onError: value => setError(formatError(value), extractTypedErrorCode(value)),
      })
    },
    // The answer is lost, so a refusal and a failure after the approval look the same: blame neither.
    onTimeout: () => failAuth(t("sync.degiro.errors.approvalUnconfirmed"), null),
  })

  const completeLogin = (id: string, code?: string) => {
    setError(null)
    complete.mutate(
      { processId: id, code },
      {
        onSuccess: () => {
          notifyConnectedOnSuccess.current = true
          resetAuth()
          setUsername("")
          setPassword("")
        },
        onError: value => {
          if (code === undefined && isLostConfirmation(value)) watchLostApproval()
          else failAuth(formatError(value), extractTypedErrorCode(value))
        },
      },
    )
  }

  if (status.isLoading) {
    return <Text type="supporting" color="secondary">{t("common.loading")}</Text>
  }

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus
        connected={connected}
        activeLabel={t("sync.degiro.sessionActive")}
        attention={!connected && needsReauth ? { label: t("sync.degiro.reauthRequired"), severity: "warning" } : undefined}
        scope={t("sync.degiro.scope")}
      >
        {status.data?.lastSyncedAt && (
          <ConnectorNote>{t("sync.degiro.lastSyncedAt")} {formatDate(status.data.lastSyncedAt)}</ConnectorNote>
        )}
      </ConnectorStatus>

      {visibleError && (
        <ConnectorErrorCard
          message={visibleError}
          code={visibleErrorCode}
          connectorId="degiro"
          onRetry={() => {
            setError(null)
            resetAuth()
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
              resetAuth()
            },
            onError: value => {
              setConfirmingDisconnect(false)
              setError(formatError(value), extractTypedErrorCode(value))
            },
          })
        }}
      />

      {(!connected || needsReauth) && authState !== "AWAITING_TOTP" && authState !== "AWAITING_APPROVAL" && (
        <form
          className="flex flex-col gap-4"
          onSubmit={event => {
            event.preventDefault()
            setError(null)
            initiate.mutate(
              { username, password },
              {
                onSuccess: result => {
                  setPassword("")
                  if (result.totpRequired || result.approvalRequired) {
                    if (!result.processId) {
                      // Shouldn't happen — the adapter rejects a blank processId before
                      // reporting a second factor. Guarded anyway: without it a malformed
                      // response strands the user on a step that can never complete.
                      setError(t("sync.degiro.errors.serverError"), "INTERNAL_ERROR")
                      setAuthState("ERROR")
                      return
                    }
                    setProcessId(result.processId)
                    if (result.totpRequired) {
                      setAuthState("AWAITING_TOTP")
                      return
                    }
                    // Nothing to type: the request stays open while the member approves.
                    setAuthState("AWAITING_APPROVAL")
                    completeLogin(result.processId)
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
          <ConnectorField
            id="degiro-panel-username" kind="login" icon={User} label={t("sync.degiro.username")}
            value={username} onChange={setUsername}
          />
          <ConnectorField
            id="degiro-panel-password" kind="password" label={t("sync.degiro.password")}
            value={password} onChange={setPassword}
          />
          <ConnectorSubmit busy={initiate.isPending} label={t("sync.degiro.connect")} />
        </form>
      )}

      {!connected && authState === "AWAITING_APPROVAL" && (
        <ConnectorWaiting icon={DeviceMobile} title={t("sync.degiro.approvalPrompt")} hint={t("sync.degiro.approvalHint")} />
      )}

      {authState === "AWAITING_TOTP" && (
        <form
          className="flex flex-col gap-4"
          onSubmit={event => {
            event.preventDefault()
            if (processId) completeLogin(processId, totpCode)
          }}
        >
          <Text type="supporting" color="secondary">{t("sync.degiro.totpPrompt")}</Text>
          <ConnectorField
            id="degiro-panel-totp" kind="otp" label={t("sync.degiro.totpCode")}
            minLength={6} maxLength={6} value={totpCode} onChange={setTotpCode}
          />
          <ConnectorSubmit busy={complete.isPending} label={t("sync.degiro.connect")} />
        </form>
      )}
    </div>
  )
}
