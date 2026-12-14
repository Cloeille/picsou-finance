import { useEffect, useRef, useState } from "react"
import {
  Bank,
  ArrowsClockwise,
  DeviceMobile,
} from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { Badge } from "@/components/ui/badge"
import { Card, CardContent } from "@/components/ui/card"
import { ConnectorField, ConnectorSessionActions, ConnectorSubmit } from "./ConnectorControls"
import { ConfirmDialog } from "@/components/shared/ConfirmDialog"
import { ConnectorErrorCard } from "./ConnectorDiagnostic"
import {
  useProviderClear,
  useProviderComplete,
  useProviderInitiate,
  useProviderStatus,
  useProviderSync,
} from "@/features/sync/hooks"
import { extractTypedErrorCode } from "@/lib/connector-report"
import { useSidecarErrors } from "@/features/sync/sidecar-errors"
import { formatDate } from "@/lib/utils"

/**
 * There is no OTP state: BoursoBank's app validation is the only second factor
 * this connector drives, so the completion request simply stays open while the
 * user approves the push on their phone. An SMS or e-mail prompt comes back as
 * `MFA_TYPE_UNSUPPORTED` instead of a form we cannot honour.
 */
type AuthState = "IDLE" | "AWAITING_APP" | "ERROR"

interface BoursoPanelProps {
  onConnected?: () => void
}
export function BoursoPanel({ onConnected }: BoursoPanelProps = {}) {
  const { t } = useTranslation()
  const [authState, setAuthState] = useState<AuthState>("IDLE")
  const [customerId, setCustomerId] = useState("")
  const [password, setPassword] = useState("")
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  const notifyConnectedOnSuccess = useRef(false)

  const status = useProviderStatus("bourso")
  const initiate = useProviderInitiate("bourso")
  const complete = useProviderComplete("bourso")
  const sync = useProviderSync("bourso")
  const logout = useProviderClear("bourso")
  const { mutate: completeMutate } = complete

  const {
    error, setError, formatSyncError, formatError,
    statusError, visibleError, visibleErrorCode, canReportError,
  } = useSidecarErrors("sync.bourso", status)

  const resetAuth = () => {
    setAuthState("IDLE")
  }

  const awaitAppValidation = (id: string) => {
    setError(null)
    completeMutate(
      { processId: id },
      {
        onSuccess: (result) => {
          notifyConnectedOnSuccess.current = true
          resetAuth()
          setCustomerId("")
          setPassword("")
          if (result.syncStatus === "SUCCESS") {
            notifyConnectedOnSuccess.current = false
            onConnected?.()
          } else {
            void status.refetch()
          }
        },
        onError: (value) => {
          setError(formatError(value), extractTypedErrorCode(value))
          setAuthState("ERROR")
        },
      }
    )
  }

  const connected = status.data?.isActive === true
  if (confirmingDisconnect && !connected && !logout.isPending) {
    setConfirmingDisconnect(false)
  }
  const syncStatus = status.data?.syncStatus ?? "IDLE"
  // What the last sync left out, shown while the session is active and that sync succeeded.
  const skipped = connected && syncStatus === "SUCCESS" ? (status.data?.skipped ?? []) : []
  const skippedPers = skipped.filter((entry) => entry.kind === "PER_UNREADABLE")
  const thirdPartyCount = skipped.length - skippedPers.length
  const isSyncing = syncStatus === "QUEUED" || syncStatus === "RUNNING"
  const requestingSync = sync.isPending || isSyncing

  useEffect(() => {
    if (syncStatus !== "SUCCESS" || !notifyConnectedOnSuccess.current) return
    notifyConnectedOnSuccess.current = false
    onConnected?.()
  }, [onConnected, syncStatus])

  if (status.isLoading)
    return (
      <p className="text-sm text-muted-foreground">{t("common.loading")}</p>
    )

  return (
    <div className="space-y-6">
      <Card size="sm">
        <CardContent>
          <Badge
            className={
              connected
                ? "bg-emerald-500/10 text-emerald-700 dark:text-emerald-400"
                : undefined
            }
            variant={connected ? "default" : "outline"}
          >
            {connected
              ? t("sync.bourso.sessionActive")
              : t("sync.bourso.noSession")}
          </Badge>
          <p className="mt-2 text-sm text-muted-foreground">
            {t("sync.bourso.scope")}
          </p>
          {isSyncing && (
            <p className="mt-2 text-sm text-muted-foreground">
              {syncStatus === "QUEUED"
                ? t("sync.bourso.queued")
                : t("sync.bourso.syncing")}
            </p>
          )}
          {syncStatus === "SUCCESS" && status.data?.lastSyncCompletedAt && (
            <p className="mt-2 text-sm text-emerald-700 dark:text-emerald-400">
              {t("sync.bourso.syncSuccess")}
              {skipped.length > 0 && (
                <span className="text-muted-foreground">
                  {" "}
                  {t("sync.bourso.skipped.count", { count: skipped.length })}
                </span>
              )}
            </p>
          )}
        </CardContent>
      </Card>

      {visibleError && (
        <ConnectorErrorCard
          message={visibleError}
          code={visibleErrorCode}
          connectorId={canReportError ? "bourso" : undefined}
          onRetry={error || statusError ? () => {
            setError(null)
            resetAuth()
            if (statusError) void status.refetch()
          } : undefined}
        />
      )}

      {skipped.length > 0 && (
        <Card size="sm">
          <CardContent className="space-y-2">
            <p className="text-sm font-medium">{t("sync.bourso.skipped.title")}</p>
            <ul className="space-y-1 text-sm text-muted-foreground">
              {skippedPers.map((entry, index) => (
                <li key={index}>
                  {entry.accountName && entry.lastSyncedAt
                    ? t("sync.bourso.skipped.per", {
                        name: entry.accountName,
                        date: formatDate(entry.lastSyncedAt),
                      })
                    : t("sync.bourso.skipped.perNew")}
                </li>
              ))}
              {thirdPartyCount > 0 && (
                <li>{t("sync.bourso.skipped.thirdParty", { count: thirdPartyCount })}</li>
              )}
            </ul>
          </CardContent>
        </Card>
      )}

      {connected && (
        <ConnectorSessionActions
          translationPrefix="sync.bourso"
          syncing={requestingSync}
          disconnecting={logout.isPending}
          onSync={() => {
            setError(null)
            sync.mutate(undefined, {
              onError: (value) => setError(formatSyncError(value), extractTypedErrorCode(value)),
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
        title={t("sync.bourso.clearSession")}
        description={t("sync.disconnectSessionConfirm")}
        confirmLabel={t("sync.bourso.clearSession")}
        variant="destructive"
        loading={logout.isPending}
        onConfirm={() => {
          setError(null)
          logout.mutate(undefined, {
            onSuccess: () => {
              setConfirmingDisconnect(false)
              notifyConnectedOnSuccess.current = false
              resetAuth()
            },
            onError: (value) => {
              setConfirmingDisconnect(false)
              setError(formatError(value), extractTypedErrorCode(value))
            },
          })
        }}
      />

      {!connected && authState === "IDLE" && (
        <form
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault()
            setError(null)
            initiate.mutate(
              { customerId, password },
              {
                onSuccess: (result) => {
                  setPassword("")
                  if (result.mfaRequired) {
                    if (!result.processId) {
                      setError(t("sync.bourso.errors.formatChanged"), "UPSTREAM_FORMAT_CHANGED")
                      setAuthState("ERROR")
                      return
                    }
                    // Nothing to type: hold the completion request open while
                    // the user approves the push in the BoursoBank app.
                    setAuthState("AWAITING_APP")
                    awaitAppValidation(result.processId)
                    return
                  }
                  notifyConnectedOnSuccess.current = true
                  setCustomerId("")
                  setAuthState("IDLE")
                  void status.refetch()
                },
                onError: (value) => {
                  setPassword("")
                  setError(formatError(value), extractTypedErrorCode(value))
                  setAuthState("ERROR")
                },
              }
            )
          }}
        >
          <Card size="sm">
            <CardContent className="space-y-4">
              <ConnectorField
                id="bourso-customer-id" kind="login" format="digits" icon={Bank} label={t("sync.bourso.customerId")}
                value={customerId} onChange={setCustomerId}
              />
              {/* The bank's virtual keyboard can only encode digits. */}
              <ConnectorField
                id="bourso-password" kind="password" format="digits" label={t("sync.bourso.password")}
                value={password} onChange={setPassword}
              />
              <ConnectorSubmit
                busy={initiate.isPending} label={t("sync.bourso.connect")} busyLabel={t("sync.bourso.connecting")}
              />
            </CardContent>
          </Card>
        </form>
      )}

      {!connected && authState === "AWAITING_APP" && (
        <Card size="sm">
          <CardContent className="flex items-center gap-3">
            <DeviceMobile className="size-5 shrink-0 text-muted-foreground" />
            <div className="flex-1 space-y-1">
              <p className="text-sm">{t("sync.bourso.appValidationPrompt")}</p>
              <p className="text-sm text-muted-foreground">
                {t("sync.bourso.appValidationHint")}
              </p>
            </div>
            <ArrowsClockwise className="size-4 shrink-0 animate-spin text-muted-foreground" />
          </CardContent>
        </Card>
      )}
    </div>
  )
}
