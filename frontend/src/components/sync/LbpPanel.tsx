import { useCallback, useEffect, useRef, useState } from "react"
import { Bank, DeviceMobile } from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { CheckboxInput } from "@astryxdesign/core/CheckboxInput"
import { Text } from "@astryxdesign/core/Text"
import { Token } from "@astryxdesign/core/Token"
import {
  ConnectorField, ConnectorNote, ConnectorSection, ConnectorSessionActions, ConnectorStatus, ConnectorSubmit,
  ConnectorWaiting,
} from "./ConnectorControls"
import { ConnectorKeypad } from "./ConnectorKeypad"
import { ConfirmDialog } from "@/components/shared/ConfirmDialog"
import { ConnectorErrorCard } from "./ConnectorDiagnostic"
import { lbpApi } from "@/features/sync/api"
import {
  useProviderClear,
  useProviderComplete,
  useProviderStatus,
  useProviderSync,
} from "@/features/sync/hooks"
import { extractTypedErrorCode } from "@/lib/connector-report"
import { useSidecarErrors, formatCountdown, isLostRequest } from "@/features/sync/sidecar-errors"
import { useAppStore } from "@/stores/app-store"

/**
 * `KEYPAD` shows the bank's virtual keypad in place of the form: the user reads
 * the pad and clicks their own digits. Picsou never stores the password; it only
 * holds the shuffled labels and the clicked positions in transit (together
 * password-equivalent), and keeps the positions in component state until Validate.
 * `AWAITING_APP` has no form: the bank pushes a Sécur'Pass notification and the
 * completion request stays open until the user approves it on their phone.
 *
 * One attempt only. A wrong password spends a bank attempt and can lock the
 * account, so nothing in this panel replays `initiate` or `keypad` after a
 * failure: after an error the form simply comes back and the user decides.
 */
type AuthState =
  | "IDLE"
  | "SUBMITTING"
  | "KEYPAD"
  | "SENDING_KEYPAD"
  | "AWAITING_APP"
  | "ERROR"

/** The bank's password is exactly 6 digits; the sidecar requires exactly 6, this UI sends 6. */
const MIN_POSITIONS = 6
const MAX_POSITIONS = 6
const MIN_IDENTIFIER = 6
const MAX_IDENTIFIER = 12
const DEFAULT_COLUMNS = 5

interface KeypadPad {
  processId: string
  keys: string[]
  columns: number
}

/** The sidecar waits this long for the human to approve on the phone (COMPLETE_WAIT_SECONDS). */
const HUMAN_WAIT_SECONDS = 150

/**
 * How long the panel keeps polling the session once the completion request is lost:
 * the backend's own window (170 s, the human wait plus collecting the session) and a margin.
 */
const LOST_COMPLETION_WAIT_MS = 180_000
const LOST_COMPLETION_POLL_MS = 3_000
/**
 * Each poll tick sends its own status read, bounded by this, rather than refetching the
 * status query: a refetch every 3 s would cancel a read slower than that, so a slow network
 * would never see the session; and waiting on one read could hang on a request that never
 * returns. Reads may overlap; the first live answer wins.
 */
const LOST_COMPLETION_READ_TIMEOUT_MS = 10_000

interface LbpPanelProps {
  onConnected?: () => void
}

export function LbpPanel({ onConnected }: LbpPanelProps = {}) {
  const { t } = useTranslation()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const [authState, setAuthState] = useState<AuthState>("IDLE")
  // `null` means untouched: fall back to the remembered identifier, if any.
  const [customerId, setCustomerId] = useState<string | null>(null)
  const [rememberIdentifier, setRememberIdentifier] = useState<boolean | null>(null)
  const [pad, setPad] = useState<KeypadPad | null>(null)
  // Key positions only (indexes in the pad's DOM order), never digits. Component
  // state only: no query, no mutation cache, no storage, no log.
  const [positions, setPositions] = useState<number[]>([])
  const [keypadSecondsLeft, setKeypadSecondsLeft] = useState(0)
  const [keypadDeadlineAt, setKeypadDeadlineAt] = useState<number | null>(null)
  const [secondsLeft, setSecondsLeft] = useState(0)
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  // When the completion request was lost: the waiting card stays and the session is polled.
  const [lostCompletionAt, setLostCompletionAt] = useState<number | null>(null)
  // Synchronous guard: state updates are async, so a fast double click could
  // otherwise reach the bank twice.
  const submitting = useRef(false)
  // Set once the login completed and its first sync was queued: the caller is told
  // "connected" only when that sync succeeded, so the accounts exist by then.
  const notifyConnectedOnSuccess = useRef(false)
  const firstSyncStarted = useRef(false)
  const authAttempt = useRef(0)

  const status = useProviderStatus("lbp")
  const complete = useProviderComplete("lbp")
  const sync = useProviderSync("lbp")
  const logout = useProviderClear("lbp")
  const { mutate: completeMutate } = complete
  const { mutate: syncMutate } = sync
  const { refetch: refetchStatus } = status

  // The identifier is the only login field Picsou may keep (encrypted at rest).
  // The password and the keypad positions are never stored. `null` means the user
  // has not edited the field yet, so the remembered value is shown and reused.
  const savedIdentifier = status.data?.savedIdentifier ?? null
  const customerIdValue = customerId ?? savedIdentifier ?? ""
  const rememberValue = rememberIdentifier ?? savedIdentifier !== null

  const {
    error, setError, setLocalError, formatSyncError, formatError,
    statusError, visibleError, visibleErrorCode, canReportError,
  } = useSidecarErrors("sync.lbp", status)

  const startFirstSync = useCallback(() => {
    if (firstSyncStarted.current) return
    firstSyncStarted.current = true
    setLostCompletionAt(null)
    setAuthState("IDLE")
    setCustomerId(null)
    setConfirmingDisconnect(false)
    void refetchStatus()
    // Armed before the call, not in its onSuccess: if the first attempt fails, the
    // manual retry must still tell the caller "connected" once the import succeeds.
    notifyConnectedOnSuccess.current = true
    syncMutate(undefined, {
      onError: (value) => setError(formatSyncError(value), extractTypedErrorCode(value)),
    })
  }, [formatSyncError, refetchStatus, setError, syncMutate])

  useEffect(() => {
    if (lostCompletionAt === null) return
    let cancelled = false
    const attempt = authAttempt.current
    const timer = setInterval(() => {
      if (Date.now() - lostCompletionAt >= LOST_COMPLETION_WAIT_MS) {
        clearInterval(timer)
        // Stop sending reads, but let a recent in-flight read confirm the login.
        // Keep its effect alive until success, a new attempt or unmount.
        setError(t("sync.lbp.errors.appValidationTimeout"), "APP_VALIDATION_TIMEOUT")
        setAuthState("ERROR")
        return
      }
      const readStartedAt = Date.now()
      void lbpApi
        .getStatusWithin(LOST_COMPLETION_READ_TIMEOUT_MS)
        .then((data) => {
          if (cancelled || attempt !== authAttempt.current) return
          if (Date.now() - readStartedAt >= LOST_COMPLETION_READ_TIMEOUT_MS) return
          if (!data?.isActive) return
          cancelled = true
          clearInterval(timer)
          setError(null)
          startFirstSync()
        })
        .catch(() => {
          // Only status reads are retried. Authentication is never replayed.
        })
    }, LOST_COMPLETION_POLL_MS)
    return () => {
      cancelled = true
      clearInterval(timer)
    }
  }, [lostCompletionAt, setError, startFirstSync, t])

  const connected = status.data?.isActive === true
  const canDisconnect = connected || savedIdentifier !== null
  if (confirmingDisconnect && !canDisconnect && !logout.isPending) {
    setConfirmingDisconnect(false)
  }
  const syncStatus = status.data?.syncStatus ?? "IDLE"
  const isSyncing = syncStatus === "QUEUED" || syncStatus === "RUNNING"
  const requestingSync = sync.isPending || isSyncing

  // If the panel was unmounted while the login completed in the background (the
  // modal closed during approval), the first sync still needs queueing on the next
  // mount: the stored session holds no accounts until then. Only decide from a
  // settled, fresh status: on remount the query serves cached data first, and a
  // lost sync response can leave a stale IDLE that would queue a second bank read
  // before the refetch lands. Only a session that never synced (IDLE) is recovered;
  // a FAILED first sync waits for the user's explicit retry.
  useEffect(() => {
    if (!status.isFetched || status.isFetching || status.isError) return
    if (!connected || syncStatus !== "IDLE" || status.data?.lastSyncCompletedAt) return
    startFirstSync()
  }, [
    connected,
    syncStatus,
    status.data?.lastSyncCompletedAt,
    status.isError,
    status.isFetched,
    status.isFetching,
    startFirstSync,
  ])


  useEffect(() => {
    if (syncStatus !== "SUCCESS" || !notifyConnectedOnSuccess.current) return
    notifyConnectedOnSuccess.current = false
    onConnected?.()
  }, [onConnected, syncStatus])

  useEffect(() => {
    if (authState !== "AWAITING_APP") return
    const timer = setInterval(() => setSecondsLeft((value) => Math.max(0, value - 1)), 1_000)
    return () => clearInterval(timer)
  }, [authState])

  // The pad is stable for a short time only: once it is out of date nothing may
  // be sent, so the keypad goes away and everything the user clicked is dropped.
  // The countdown is recomputed from an absolute deadline, so a suspended or
  // backgrounded tab shows the true remaining time when it resumes.
  useEffect(() => {
    if (authState !== "KEYPAD") return
    const tick = () =>
      setKeypadSecondsLeft(
        keypadDeadlineAt === null ? 0 : Math.max(0, Math.ceil((keypadDeadlineAt - Date.now()) / 1_000)),
      )
    tick()
    const timer = setInterval(tick, 250)
    return () => clearInterval(timer)
  }, [authState, keypadDeadlineAt])

  const expired = authState === "KEYPAD" && keypadSecondsLeft <= 0
  if (expired) {
    // Derived during render (React's "adjust state on change" pattern), not in an effect.
    setPad(null)
    setPositions([])
    setKeypadSecondsLeft(0)
    setKeypadDeadlineAt(null)
    setError(t("sync.lbp.errors.keypadExpired"), "KEYPAD_EXPIRED")
    setAuthState("ERROR")
  }

  const resetKeypad = () => {
    setPad(null)
    setPositions([])
    setKeypadSecondsLeft(0)
    setKeypadDeadlineAt(null)
  }

  const cancelKeypad = () => {
    if (authState !== "KEYPAD") return
    resetKeypad()
    setError(null)
    setAuthState("IDLE")
  }

  const awaitSecurPass = (processId: string) => {
    // One completion call: only session status may be polled if its answer is lost.
    completeMutate(
      { processId },
      {
        onSuccess: startFirstSync,
        onError: (value) => {
          if (isLostRequest(value)) {
            // Keep the waiting card: the session status tells whether it went through.
            // Recovery gets a full window even if the approval countdown already elapsed.
            setSecondsLeft(LOST_COMPLETION_WAIT_MS / 1_000)
            setLostCompletionAt(Date.now())
            return
          }
          setError(formatError(value), extractTypedErrorCode(value))
          setAuthState("ERROR")
        },
      }
    )
  }

  const submit = async () => {
    if (submitting.current) return
    if (customerIdValue.length < MIN_IDENTIFIER || customerIdValue.length > MAX_IDENTIFIER || !/^\d+$/.test(customerIdValue)) {
      setLocalError(t("sync.lbp.errors.invalidIdentifier"))
      setAuthState("ERROR")
      return
    }
    submitting.current = true
    authAttempt.current += 1
    firstSyncStarted.current = false
    notifyConnectedOnSuccess.current = false
    setLostCompletionAt(null)
    setError(null)
    setAuthState("SUBMITTING")
    try {
      const result = await lbpApi.initiateAuth(customerIdValue, rememberValue)
      const keys = result.keypad?.keys
      // Mirror the backend's keypad guard: ten distinct digit labels, or nothing is
      // clickable. The backend refuses such a keypad too, but the UI must not render
      // one if it ever arrives.
      const safeKeypad =
        Array.isArray(keys) &&
        keys.length === 10 &&
        new Set(keys).size === 10 &&
        keys.every(key => typeof key === "string" && /^[0-9]$/.test(key))
      if (!result.processId || !safeKeypad) {
        setError(t("sync.lbp.errors.formatChanged"), "UPSTREAM_FORMAT_CHANGED")
        setAuthState("ERROR")
        return
      }
      const columns = Number(result.keypad.columns)
      const expires = Math.max(0, Math.floor(result.expiresInSeconds ?? 0))
      setPad({
        processId: result.processId,
        keys,
        columns: Number.isInteger(columns) && columns >= 1 && columns <= 10 ? columns : DEFAULT_COLUMNS,
      })
      setPositions([])
      setKeypadSecondsLeft(expires)
      setKeypadDeadlineAt(Date.now() + expires * 1_000)
      setAuthState("KEYPAD")
    } catch (value) {
      setError(formatError(value), extractTypedErrorCode(value))
      setAuthState("ERROR")
    } finally {
      submitting.current = false
    }
  }

  const pressKey = (index: number) => {
    if (authState !== "KEYPAD") return
    setPositions((current) => (current.length >= MAX_POSITIONS ? current : [...current, index]))
  }

  const validateKeypad = async () => {
    if (!pad || authState !== "KEYPAD" || submitting.current) return
    if (positions.length < MIN_POSITIONS || positions.length > MAX_POSITIONS) return
    if (keypadDeadlineAt !== null && Date.now() > keypadDeadlineAt) {
      // The browser was suspended past the TTL: the backend would refuse it anyway.
      resetKeypad()
      setError(t("sync.lbp.errors.keypadExpired"), "KEYPAD_EXPIRED")
      setAuthState("ERROR")
      return
    }
    submitting.current = true
    const { processId } = pad
    const sent = positions
    setAuthState("SENDING_KEYPAD")
    // The request owns the only copy from here on: nothing of it stays in state.
    resetKeypad()
    try {
      await lbpApi.sendKeypad(processId, sent)
      // The keypad TTL is over: the user now only has the sidecar's 150 s human
      // wait to approve, so that is what the countdown shows.
      setSecondsLeft(HUMAN_WAIT_SECONDS)
      setAuthState("AWAITING_APP")
      awaitSecurPass(processId)
    } catch (value) {
      setError(formatError(value), extractTypedErrorCode(value))
      setAuthState("ERROR")
    } finally {
      submitting.current = false
    }
  }

  if (status.isLoading) return <Text type="supporting" color="secondary">{t("common.loading")}</Text>

  const keypadUp = authState === "KEYPAD" && pad !== null
  const showForm = !connected && authState !== "AWAITING_APP" && !keypadUp
  const pending =
    authState === "SUBMITTING" || authState === "KEYPAD" || authState === "SENDING_KEYPAD"

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus connected={connected} activeLabel={t("sync.lbp.sessionActive")} scope={t("sync.lbp.scope")}>
        {isSyncing && (
          <ConnectorNote>{syncStatus === "QUEUED" ? t("sync.lbp.queued") : t("sync.lbp.syncing")}</ConnectorNote>
        )}
        {(status.data?.pendingConflicts ?? 0) > 0 && (
          <ConnectorNote>{t("sync.lbp.pendingConflicts")}</ConnectorNote>
        )}
        {syncStatus === "SUCCESS" && status.data?.lastSyncCompletedAt && (status.data?.pendingConflicts ?? 0) === 0 && (
          <ConnectorNote tone="success">{t("sync.lbp.syncSuccess")}</ConnectorNote>
        )}
      </ConnectorStatus>

      {visibleError && (
        <ConnectorErrorCard
          message={visibleError}
          code={visibleErrorCode}
          connectorId={canReportError ? "lbp" : undefined}
          onRetry={statusError && !error ? () => void status.refetch() : undefined}
        />
      )}

      {(connected || savedIdentifier !== null) && (
        <>
          <ConnectorSessionActions
            translationPrefix="sync.lbp"
            syncing={requestingSync}
            disconnecting={logout.isPending}
            onSync={connected ? () => {
              setError(null)
              sync.mutate(undefined, {
                onError: (value) => setError(formatSyncError(value), extractTypedErrorCode(value)),
              })
            } : undefined}
            onDisconnect={() => setConfirmingDisconnect(true)}
          />

          {connected && (status.data?.unsupported.length ?? 0) > 0 && (
            <ConnectorSection className="gap-2">
              <Text weight="medium">{t("sync.lbp.unsupportedTitle")}</Text>
              <Text type="supporting" color="secondary">{t("sync.lbp.unsupportedHint")}</Text>
              {/* Family code only: the contract id is never shown. */}
              <ul className="flex flex-wrap gap-2">
                {status.data?.unsupported.map((contract, index) => (
                  <li key={`${contract.familyCode}-${index}`}>
                    <Token label={contract.familyCode} />
                  </li>
                ))}
              </ul>
            </ConnectorSection>
          )}
        </>
      )}

      {showForm && (
        <form
          // submit() checks the identifier and shows the bank's translated length limits.
          noValidate
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault()
            void submit()
          }}
        >
          <ConnectorField
            id="lbp-customer-id" kind="text" format="digits" icon={Bank} label={t("sync.lbp.customerId")}
            minLength={MIN_IDENTIFIER} maxLength={MAX_IDENTIFIER} value={customerIdValue} onChange={setCustomerId}
          />
          <CheckboxInput
            id="lbp-remember-identifier"
            label={t("sync.lbp.rememberIdentifier")}
            description={desktopMode ? t("sync.lbp.rememberIdentifierHintDesktop") : t("sync.lbp.rememberIdentifierHint")}
            value={rememberValue}
            onChange={setRememberIdentifier}
          />
          <ConnectorSubmit
            busy={pending} label={t("sync.lbp.connect")} busyLabel={t("sync.lbp.connecting")}
          />
        </form>
      )}

      {keypadUp && pad && (
        <ConnectorKeypad
          testIdPrefix="lbp"
          title={t("sync.lbp.keypad.title")}
          description={t("sync.lbp.keypad.description")}
          columns={pad.columns}
          // The ten shuffled digit labels. The user clicks their own digits; only the clicked
          // positions leave this component.
          keys={pad.keys}
          keyLabel={(index) => pad.keys[index]}
          enteredCount={positions.length}
          enteredLabel={t("sync.lbp.keypad.entered", { count: positions.length })}
          countdownLabel={t("sync.lbp.keypad.countdownLabel")}
          secondsLeft={keypadSecondsLeft}
          canValidate={positions.length >= MIN_POSITIONS && positions.length <= MAX_POSITIONS}
          onPress={pressKey}
          onClear={() => setPositions([])}
          onCancel={cancelKeypad}
          onValidate={() => void validateKeypad()}
          labels={{
            cancel: t("sync.lbp.keypad.cancel"),
            clear: t("sync.lbp.keypad.clear"),
            validate: t("sync.lbp.keypad.validate"),
          }}
        />
      )}

      {!connected && authState === "AWAITING_APP" && (
        <ConnectorWaiting icon={DeviceMobile} title={t("sync.lbp.securPassPrompt")} hint={t("sync.lbp.securPassHint")}>
          <Text type="supporting" color="secondary">
            {t("sync.lbp.countdownLabel")}{" "}
            <span data-testid="lbp-countdown" className="font-medium tabular-nums">
              {formatCountdown(secondsLeft)}
            </span>
          </Text>
        </ConnectorWaiting>
      )}

      <ConfirmDialog
        open={confirmingDisconnect}
        onOpenChange={(open) => {
          if (!open && !logout.isPending) setConfirmingDisconnect(false)
        }}
        title={t("sync.lbp.clearSession")}
        description={t("sync.lbp.disconnectConfirm")}
        confirmLabel={t("sync.lbp.disconnectConfirmAction")}
        variant="destructive"
        loading={logout.isPending}
        onConfirm={() => {
          setError(null)
          logout.mutate(undefined, {
            onSuccess: () => {
              notifyConnectedOnSuccess.current = false
              setConfirmingDisconnect(false)
              setAuthState("IDLE")
            },
            onError: (value) => {
              setConfirmingDisconnect(false)
              setError(formatError(value), extractTypedErrorCode(value))
            },
          })
        }}
      />
    </div>
  )
}
