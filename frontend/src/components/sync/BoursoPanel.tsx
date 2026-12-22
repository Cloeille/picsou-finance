import { useEffect, useRef, useState } from "react"
import { Bank, DeviceMobile } from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { Button } from "@astryxdesign/core/Button"
import { Text } from "@astryxdesign/core/Text"
import {
  ConnectorField, ConnectorNote, ConnectorSection, ConnectorSessionActions, ConnectorStatus, ConnectorSubmit,
  ConnectorWaiting,
} from "./ConnectorControls"
import { ConfirmDialog } from "@/components/shared/ConfirmDialog"
import { ConnectorErrorCard } from "./ConnectorDiagnostic"
import {
  useProviderClear,
  useProviderComplete,
  useProviderInitiate,
  useProviderStatus,
  useProviderSync,
  useBoursoBrowserPairAvailability,
  usePairBoursoBrowser,
} from "@/features/sync/hooks"
import { extractTypedErrorCode } from "@/lib/connector-report"
import { useSidecarErrors } from "@/features/sync/sidecar-errors"
import { formatDate } from "@/lib/utils"
import type { BoursoSessionStatus } from "@/types/api"

/**
 * There is no OTP state: BoursoBank's app validation is the only second factor
 * this connector drives, so the completion request simply stays open while the
 * user approves the push on their phone. An SMS or e-mail prompt comes back as
 * `MFA_TYPE_UNSUPPORTED` instead of a form we cannot honour.
 */
type AuthState = "IDLE" | "AWAITING_APP" | "BROWSER_PAIR" | "ERROR"

interface BoursoPanelProps {
  onConnected?: () => void
}
export function BoursoPanel({ onConnected }: BoursoPanelProps = {}) {
  const { t } = useTranslation()
  const [authState, setAuthState] = useState<AuthState>("IDLE")
  const [customerId, setCustomerId] = useState("")
  const [password, setPassword] = useState("")
  const [pairingCode, setPairingCode] = useState("")
  const [pairFailed, setPairFailed] = useState(false)
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  const notifyConnectedOnSuccess = useRef(false)

  const status = useProviderStatus("bourso")
  const initiate = useProviderInitiate("bourso")
  const complete = useProviderComplete("bourso")
  const sync = useProviderSync("bourso")
  const logout = useProviderClear("bourso")
  const browserPair = useBoursoBrowserPairAvailability()
  const pair = usePairBoursoBrowser()
  const canPair = browserPair.data?.available === true
  const canSubmitPair = canPair && /^[0-9A-F]{20}$/.test(pairingCode) && !pair.isPending
  const { mutate: completeMutate } = complete

  const {
    error, setError, formatSyncError, formatError,
    statusError, visibleError, visibleErrorCode, canReportError,
  } = useSidecarErrors("sync.bourso", status)

  const resetAuth = () => {
    setAuthState("IDLE")
  }

  const finishLogin = (result: BoursoSessionStatus) => {
    notifyConnectedOnSuccess.current = result.syncStatus !== "SUCCESS"
    resetAuth()
    setCustomerId("")
    setPassword("")
    if (result.syncStatus === "SUCCESS") onConnected?.()
    else void status.refetch()
  }

  const awaitAppValidation = (id: string) => {
    setError(null)
    completeMutate(
      { processId: id },
      {
        onSuccess: finishLogin,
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

  if (status.isLoading) return <Text type="supporting" color="secondary">{t("common.loading")}</Text>

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus connected={connected} activeLabel={t("sync.bourso.sessionActive")} scope={t("sync.bourso.scope")}>
        {isSyncing && (
          <ConnectorNote>{syncStatus === "QUEUED" ? t("sync.bourso.queued") : t("sync.bourso.syncing")}</ConnectorNote>
        )}
        {syncStatus === "SUCCESS" && status.data?.lastSyncCompletedAt && (
          <ConnectorNote tone="success">
            {t("sync.bourso.syncSuccess")}
            {skipped.length > 0 && (
              <span className="text-muted-foreground">
                {" "}
                {t("sync.bourso.skipped.count", { count: skipped.length })}
              </span>
            )}
          </ConnectorNote>
        )}
      </ConnectorStatus>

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
        <ConnectorSection className="gap-2">
          <Text weight="medium">{t("sync.bourso.skipped.title")}</Text>
          <ul className="flex flex-col gap-1">
            {skippedPers.map((entry, index) => (
              <li key={index}>
                <Text type="supporting" color="secondary">
                  {entry.accountName && entry.lastSyncedAt
                    ? t("sync.bourso.skipped.per", {
                        name: entry.accountName,
                        date: formatDate(entry.lastSyncedAt),
                      })
                    : t("sync.bourso.skipped.perNew")}
                </Text>
              </li>
            ))}
            {thirdPartyCount > 0 && (
              <li>
                <Text type="supporting" color="secondary">
                  {t("sync.bourso.skipped.thirdParty", { count: thirdPartyCount })}
                </Text>
              </li>
            )}
          </ul>
        </ConnectorSection>
      )}

      {connected && authState !== "BROWSER_PAIR" && (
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

      {authState === "BROWSER_PAIR" && (
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault()
            if (!canSubmitPair) return
            setPairFailed(false)
            setPairingCode("")
            pair.mutate(pairingCode, {
              onSuccess: finishLogin,
              onError: () => setPairFailed(true),
              onSettled: () => pair.reset(),
            })
          }}
        >
          <Text>{t("sync.bourso.browserPair.instructions")}</Text>
          <ConnectorField
            id="bourso-pair-code" kind="text" format="alphanumeric" label={t("sync.bourso.browserPair.code")}
            value={pairingCode} onChange={(value) => setPairingCode(value.toUpperCase())} minLength={20} maxLength={20}
            disabled={pair.isPending}
            error={pairFailed || !canPair ? t("sync.bourso.browserPair.error") : undefined}
          />
          <div className="flex flex-wrap gap-2">
            <ConnectorSubmit busy={pair.isPending} label={t("sync.bourso.browserPair.submit")} layout="compact" />
            <Button
              type="button" variant="secondary" size="sm" label={t("common.cancel")} isDisabled={pair.isPending}
              onClick={() => {
                setPairingCode("")
                resetAuth()
              }}
            />
          </div>
        </form>
      )}

      {canPair && authState !== "BROWSER_PAIR" && authState !== "AWAITING_APP" && (
        <div className="flex">
          <Button
            type="button" variant="secondary" label={t("sync.bourso.browserPair.open")}
            isDisabled={requestingSync || initiate.isPending || logout.isPending}
            onClick={() => {
              setPassword("")
              setError(null)
              setPairFailed(false)
              setAuthState("BROWSER_PAIR")
            }}
          />
        </div>
      )}

      {!connected && authState === "IDLE" && (
        <form
          className="flex flex-col gap-4"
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
        </form>
      )}

      {!connected && authState === "AWAITING_APP" && (
        <ConnectorWaiting
          icon={DeviceMobile}
          title={t("sync.bourso.appValidationPrompt")}
          hint={t("sync.bourso.appValidationHint")}
        >
          {canPair && <Text type="supporting">{t("sync.bourso.browserPair.pushHint")}</Text>}
        </ConnectorWaiting>
      )}
    </div>
  )
}
