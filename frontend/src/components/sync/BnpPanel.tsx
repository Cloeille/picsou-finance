import { useCallback, useEffect, useRef, useState } from "react"
import {
  Bank,
  ArrowsClockwise,
  DeviceMobile,
} from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card, CardContent } from "@/components/ui/card"
import { ConnectorField, ConnectorSessionActions, ConnectorSubmit } from "./ConnectorControls"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { ConfirmDialog } from "@/components/shared/ConfirmDialog"
import { ConnectorErrorCard } from "./ConnectorDiagnostic"
import { bnpApi } from "@/features/sync/api"
import {
  useProviderClear,
  useProviderComplete,
  useProviderStatus,
  useProviderSync,
} from "@/features/sync/hooks"
import { extractTypedErrorCode } from "@/lib/connector-report"
import { useSidecarErrors, formatCountdown, isLostRequest } from "@/features/sync/sidecar-errors"
import type { BnpBrand } from "@/types/api"

/**
 * BNP Paribas and Hello bank! share one connector (one session per member, the brand picks
 * the bank's site).
 *
 * `KEYPAD` is a pop-up showing the bank's virtual keypad (ten keys in the bank's shuffled
 * order): the member clicks the keys showing their own digits. Picsou never stores the
 * password, and keeps only the clicked positions (password-equivalent) in component state until
 * Validate. The second factor then depends on the member's bank settings and the bank decides:
 * `AWAITING_APP` (approve in the bank's app, the completion request stays open) or
 * `AWAITING_CODE` (type the SMS code, which is sent once and dropped).
 *
 * One attempt only. A wrong password spends a bank attempt and can lock the access, so nothing
 * here replays `initiate` or `keypad` after a failure. A mistyped SMS code may be typed again.
 *
 * UNVERIFIED against a live account: the keypad, both second factors and the product coverage
 * follow the open-source woob module (docs/features/bnp-paribas.md, "Verification boundary").
 */
type AuthState =
  | "IDLE"
  | "SUBMITTING"
  | "KEYPAD"
  | "SENDING_KEYPAD"
  | "AWAITING_APP"
  | "AWAITING_CODE"
  | "SENDING_CODE"
  | "WEBVIEW_STARTING"
  | "WEBVIEW_WAITING"
  | "WEBVIEW_FETCHING"
  | "ERROR"

/** The bank's password is exactly 6 digits; the sidecar and backend require exactly 6. */
const POSITIONS = 6
const PAD_SIZE = 10
const MIN_IDENTIFIER = 7
const MAX_IDENTIFIER = 10
const CODE_PATTERN = /^\d{4,10}$/
const DEFAULT_COLUMNS = 5
const BRANDS: BnpBrand[] = ["bnp", "hellobank"]

/** The sidecar waits this long for the human to approve in the app (APP_APPROVAL_SECONDS). */
const HUMAN_WAIT_SECONDS = 180
/** The backend's own window (200 s) and a margin. */
const LOST_COMPLETION_WAIT_MS = 210_000
const LOST_COMPLETION_POLL_MS = 3_000
/** Each poll tick is its own bounded status read; reads may overlap, the first live answer wins. */
const LOST_COMPLETION_READ_TIMEOUT_MS = 10_000
const WEBVIEW_POLL_MS = 1_500

/** Ten distinct single digits, or nothing is clickable. */
function safeKeys(keys: unknown): keys is string[] {
  return (
    Array.isArray(keys) &&
    keys.length === PAD_SIZE &&
    new Set(keys).size === PAD_SIZE &&
    keys.every((key) => typeof key === "string" && /^[0-9]$/.test(key))
  )
}

interface KeypadPad {
  processId: string
  keys: string[]
  columns: number
}

interface BnpPanelProps {
  onConnected?: () => void
}

export function BnpPanel({ onConnected }: BnpPanelProps = {}) {
  const { t } = useTranslation()
  const [authState, setAuthState] = useState<AuthState>("IDLE")
  const [customerId, setCustomerId] = useState("")
  const [brand, setBrand] = useState<BnpBrand>("bnp")
  const [pad, setPad] = useState<KeypadPad | null>(null)
  // Key positions only (reading order), never digits. Component state only: no query, no
  // mutation cache, no storage, no log.
  const [positions, setPositions] = useState<number[]>([])
  const [keypadSecondsLeft, setKeypadSecondsLeft] = useState(0)
  const [keypadDeadlineAt, setKeypadDeadlineAt] = useState<number | null>(null)
  const [secondsLeft, setSecondsLeft] = useState(0)
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  // The attempt waiting for the SMS code, and the code being typed (never kept past sending).
  const [codeProcessId, setCodeProcessId] = useState<string | null>(null)
  const [code, setCode] = useState("")
  const [webviewProcessId, setWebviewProcessId] = useState<string | null>(null)
  const [lostCompletionAt, setLostCompletionAt] = useState<number | null>(null)
  const submitting = useRef(false)
  const notifyConnectedOnSuccess = useRef(false)
  const firstSyncStarted = useRef(false)
  const authAttempt = useRef(0)

  const status = useProviderStatus("bnp")
  const complete = useProviderComplete("bnp")
  const sync = useProviderSync("bnp")
  const logout = useProviderClear("bnp")
  const { mutate: completeMutate } = complete
  const { mutate: syncMutate } = sync
  const { refetch: refetchStatus } = status

  const {
    error, setError, setLocalError, messageForCode, formatSyncError, formatError,
    statusError, visibleError, visibleErrorCode, canReportError,
  } = useSidecarErrors("sync.bnp", status)

  const startFirstSync = useCallback(() => {
    if (firstSyncStarted.current) return
    firstSyncStarted.current = true
    setLostCompletionAt(null)
    setAuthState("IDLE")
    setCustomerId("")
    setCode("")
    setCodeProcessId(null)
    setConfirmingDisconnect(false)
    void refetchStatus()
    // Armed before the call: a manual retry after a failed first import must still tell the
    // caller "connected" once it succeeds.
    notifyConnectedOnSuccess.current = true
    syncMutate(undefined, { onError: (value) => setError(formatSyncError(value), extractTypedErrorCode(value)) })
  }, [formatSyncError, refetchStatus, setError, syncMutate])

  useEffect(() => {
    if (lostCompletionAt === null) return
    let cancelled = false
    const attempt = authAttempt.current
    const timer = setInterval(() => {
      if (Date.now() - lostCompletionAt >= LOST_COMPLETION_WAIT_MS) {
        clearInterval(timer)
        setError(t("sync.bnp.errors.appValidationTimeout"), "APP_VALIDATION_TIMEOUT")
        setAuthState("ERROR")
        return
      }
      const readStartedAt = Date.now()
      void bnpApi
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
  if (confirmingDisconnect && !connected && !logout.isPending) {
    setConfirmingDisconnect(false)
  }
  const webviewSupported = status.data?.webviewLoginSupported === true
  const syncStatus = status.data?.syncStatus ?? "IDLE"
  const isSyncing = syncStatus === "QUEUED" || syncStatus === "RUNNING"
  const requestingSync = sync.isPending || isSyncing

  useEffect(() => {
    if (!webviewProcessId) return
    if (authState !== "WEBVIEW_WAITING" && authState !== "WEBVIEW_FETCHING") return
    let cancelled = false
    let inFlight = false
    const timer = setInterval(() => {
      if (inFlight) return
      inFlight = true
      void bnpApi
        .getWebviewStatus(webviewProcessId)
        .then((res) => {
          if (cancelled) return
          if (res.status === "WAITING_LOGIN") {
            setAuthState("WEBVIEW_WAITING")
          } else if (res.status === "FETCHING") {
            setAuthState("WEBVIEW_FETCHING")
          } else if (res.status === "SYNCING" || res.status === "DONE") {
            cancelled = true
            clearInterval(timer)
            setWebviewProcessId(null)
            setError(null)
            setAuthState("IDLE")
            firstSyncStarted.current = true
            notifyConnectedOnSuccess.current = true
            void refetchStatus()
          } else if (res.status === "CANCELLED") {
            cancelled = true
            clearInterval(timer)
            setWebviewProcessId(null)
            setError(null)
            setAuthState("IDLE")
          } else if (res.status === "FAILED") {
            cancelled = true
            clearInterval(timer)
            setWebviewProcessId(null)
            setError(messageForCode(res.errorCode), res.errorCode ?? null)
            setAuthState("ERROR")
          }
        })
        .catch((value) => {
          if (cancelled) return
          cancelled = true
          clearInterval(timer)
          setWebviewProcessId(null)
          setError(formatError(value), extractTypedErrorCode(value))
          setAuthState("ERROR")
        })
        .finally(() => {
          inFlight = false
        })
    }, WEBVIEW_POLL_MS)
    return () => {
      cancelled = true
      clearInterval(timer)
    }
  }, [authState, formatError, messageForCode, refetchStatus, setError, t, webviewProcessId])

  // A login that finished while the panel was unmounted still needs its first sync queued:
  // the stored session holds no accounts until then. Decided only from a settled, fresh
  // status; a FAILED first sync waits for the member's explicit retry.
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

  // The pad is stable for a short time only: once out of date nothing may be sent. The
  // countdown comes from an absolute deadline, so a suspended tab shows the true remaining time.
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

  const resetKeypad = () => {
    setPad(null)
    setPositions([])
    setKeypadSecondsLeft(0)
    setKeypadDeadlineAt(null)
  }

  const expired = authState === "KEYPAD" && keypadSecondsLeft <= 0
  if (expired) {
    // Derived during render (React's "adjust state on change" pattern), not in an effect.
    resetKeypad()
    setError(t("sync.bnp.errors.keypadExpired"), "KEYPAD_EXPIRED")
    setAuthState("ERROR")
  }

  const cancelKeypad = () => {
    if (authState !== "KEYPAD") return
    resetKeypad()
    setError(null)
    setAuthState("IDLE")
  }

  const awaitApproval = (processId: string) => {
    // One completion call: only session status may be polled if its answer is lost.
    completeMutate(
      { processId },
      {
        onSuccess: startFirstSync,
        onError: (value) => {
          if (isLostRequest(value)) {
            // Keep the waiting card: the session status tells whether it went through.
            setSecondsLeft(LOST_COMPLETION_WAIT_MS / 1_000)
            setLostCompletionAt(Date.now())
            return
          }
          setError(formatError(value), extractTypedErrorCode(value))
          setAuthState("ERROR")
        },
      },
    )
  }

  const submit = async () => {
    if (submitting.current) return
    if (
      customerId.length < MIN_IDENTIFIER ||
      customerId.length > MAX_IDENTIFIER ||
      !/^\d+$/.test(customerId)
    ) {
      setLocalError(t("sync.bnp.errors.invalidIdentifier"))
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
      const result = await bnpApi.initiateAuth(customerId, brand)
      const keys = result.keypad?.keys
      if (!result.processId || !safeKeys(keys)) {
        setError(t("sync.bnp.errors.formatChanged"), "UPSTREAM_FORMAT_CHANGED")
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

  const pressTile = (index: number) => {
    if (authState !== "KEYPAD") return
    setPositions((current) => (current.length >= POSITIONS ? current : [...current, index]))
  }

  const validateKeypad = async () => {
    if (!pad || authState !== "KEYPAD" || submitting.current) return
    if (positions.length !== POSITIONS) return
    if (keypadDeadlineAt !== null && Date.now() > keypadDeadlineAt) {
      resetKeypad()
      setError(t("sync.bnp.errors.keypadExpired"), "KEYPAD_EXPIRED")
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
      const ack = await bnpApi.sendKeypad(processId, sent)
      if (ack.status === "CODE_REQUIRED") {
        setCode("")
        setCodeProcessId(processId)
        setAuthState("AWAITING_CODE")
      } else if (ack.status === "APPROVAL_PENDING") {
        setSecondsLeft(HUMAN_WAIT_SECONDS)
        setAuthState("AWAITING_APP")
        awaitApproval(processId)
      } else {
        // An answer this panel does not know is never guessed at.
        setError(t("sync.bnp.errors.mfaUnsupported"), "MFA_TYPE_UNSUPPORTED")
        setAuthState("ERROR")
      }
    } catch (value) {
      setError(formatError(value), extractTypedErrorCode(value))
      setAuthState("ERROR")
    } finally {
      submitting.current = false
    }
  }

  const submitCode = () => {
    if (!codeProcessId || authState !== "AWAITING_CODE" || submitting.current) return
    if (!CODE_PATTERN.test(code)) {
      setLocalError(t("sync.bnp.errors.invalidCode"))
      return
    }
    submitting.current = true
    const processId = codeProcessId
    const sent = code
    setError(null)
    setCode("")
    setAuthState("SENDING_CODE")
    completeMutate(
      { processId, code: sent },
      {
        onSuccess: () => {
          submitting.current = false
          startFirstSync()
        },
        onError: (value) => {
          submitting.current = false
          if (extractTypedErrorCode(value) === "INVALID_OTP") {
            // The attempt is still open on the bank's side: the code may be typed again.
            setError(t("sync.bnp.errors.invalidCode"), "INVALID_OTP")
            setAuthState("AWAITING_CODE")
            return
          }
          setCodeProcessId(null)
          setError(formatError(value), extractTypedErrorCode(value))
          setAuthState("ERROR")
        },
      },
    )
  }

  const startWebviewLogin = async () => {
    if (submitting.current) return
    submitting.current = true
    firstSyncStarted.current = false
    notifyConnectedOnSuccess.current = false
    setError(null)
    setAuthState("WEBVIEW_STARTING")
    try {
      const result = await bnpApi.startWebview(brand)
      if (!result.processId) {
        setError(t("sync.bnp.errors.serverError"), "INTERNAL_ERROR")
        setAuthState("ERROR")
        return
      }
      setWebviewProcessId(result.processId)
      setAuthState("WEBVIEW_WAITING")
    } catch (value) {
      setError(formatError(value), extractTypedErrorCode(value))
      setAuthState("ERROR")
    } finally {
      submitting.current = false
    }
  }

  const cancelWebviewLogin = () => {
    const pid = webviewProcessId
    setWebviewProcessId(null)
    setError(null)
    setAuthState("IDLE")
    if (pid) {
      void bnpApi.cancelWebview(pid).catch(() => {
        // Best effort: window may already be closed.
      })
    }
  }

  if (status.isLoading) return <p className="text-sm text-muted-foreground">{t("common.loading")}</p>

  const webviewInProgress =
    authState === "WEBVIEW_WAITING" || authState === "WEBVIEW_FETCHING"
  const waiting =
    authState === "AWAITING_APP" ||
    authState === "AWAITING_CODE" ||
    authState === "SENDING_CODE" ||
    webviewInProgress
  const showForm = !connected && !waiting
  const pending =
    authState === "SUBMITTING" ||
    authState === "KEYPAD" ||
    authState === "SENDING_KEYPAD" ||
    authState === "WEBVIEW_STARTING"
  const selectedBrandLabel = t(`sync.bnp.brands.${brand}`)
  const sessionExpired = status.data?.lastSyncError === "SESSION_EXPIRED"

  return (
    <div className="space-y-6">
      <Card size="sm">
        <CardContent>
          <Badge
            className={connected ? "bg-emerald-500/10 text-emerald-700 dark:text-emerald-400" : undefined}
            variant={connected ? "default" : "outline"}
          >
            {connected ? t("sync.bnp.sessionActive") : t("sync.bnp.noSession")}
          </Badge>
          <p className="mt-2 text-sm text-muted-foreground">{t("sync.bnp.scope")}</p>
          {isSyncing && (
            <p className="mt-2 text-sm text-muted-foreground">
              {syncStatus === "QUEUED" ? t("sync.bnp.queued") : t("sync.bnp.syncing")}
            </p>
          )}
          {syncStatus === "SUCCESS" && status.data?.lastSyncCompletedAt && (
            <p className="mt-2 text-sm text-emerald-700 dark:text-emerald-400">
              {t("sync.bnp.syncSuccess")}
            </p>
          )}
        </CardContent>
      </Card>

      {visibleError && (
        <ConnectorErrorCard
          message={visibleError}
          code={visibleErrorCode}
          connectorId={canReportError ? "bnp" : undefined}
          onRetry={statusError && !error ? () => void status.refetch() : undefined}
        />
      )}

      {connected && (
        <>
          <ConnectorSessionActions
            translationPrefix="sync.bnp"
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

          {(status.data?.unsupported.length ?? 0) > 0 && (
            <Card size="sm">
              <CardContent className="space-y-2">
                <p className="text-sm font-medium">{t("sync.bnp.unsupportedTitle")}</p>
                <p className="text-sm text-muted-foreground">{t("sync.bnp.unsupportedHint")}</p>
                {/* Family code only: the contract id is never shown. */}
                <ul className="flex flex-wrap gap-2">
                  {status.data?.unsupported.map((product, index) => (
                    <li key={`${product.familyCode}-${index}`}>
                      <Badge variant="outline">
                        <span>{product.familyCode}</span>
                      </Badge>
                    </li>
                  ))}
                </ul>
              </CardContent>
            </Card>
          )}
        </>
      )}

      {showForm && webviewSupported && (
        <Card size="sm">
          <CardContent className="space-y-4">
            <fieldset className="space-y-2">
              <legend className="text-sm font-medium">{t("sync.bnp.brand")}</legend>
              <div className="flex flex-wrap gap-4">
                {BRANDS.map((value) => (
                  <label key={value} className="flex items-center gap-2 text-sm">
                    <input
                      type="radio"
                      name="bnp-brand"
                      value={value}
                      checked={brand === value}
                      onChange={() => setBrand(value)}
                      className="size-4 accent-primary"
                    />
                    {t(`sync.bnp.brands.${value}`)}
                  </label>
                ))}
              </div>
            </fieldset>
            <p className="text-sm text-muted-foreground">{t("sync.bnp.webview.hint")}</p>
            <Button type="button" disabled={pending} onClick={() => void startWebviewLogin()}>
              {pending ? <ArrowsClockwise className="animate-spin" /> : <Bank />}
              {pending
                ? t("sync.bnp.connecting")
                : sessionExpired
                  ? t("sync.bnp.webview.reconnect", { brand: selectedBrandLabel })
                  : t("sync.bnp.webview.connect", { brand: selectedBrandLabel })}
            </Button>
          </CardContent>
        </Card>
      )}

      {!connected && webviewInProgress && (
        <Card size="sm">
          <CardContent className="flex items-center gap-3">
            <ArrowsClockwise className="size-5 shrink-0 animate-spin text-muted-foreground" />
            <div className="flex-1 space-y-1">
              <p className="text-sm">
                {authState === "WEBVIEW_FETCHING"
                  ? t("sync.bnp.webview.fetching")
                  : t("sync.bnp.webview.waiting", { brand: selectedBrandLabel })}
              </p>
              {authState === "WEBVIEW_WAITING" && (
                <p className="text-sm text-muted-foreground">{t("sync.bnp.webview.waitingHint")}</p>
              )}
            </div>
            {authState === "WEBVIEW_WAITING" && (
              <Button type="button" variant="outline" size="sm" onClick={cancelWebviewLogin}>
                {t("common.cancel")}
              </Button>
            )}
          </CardContent>
        </Card>
      )}

      {showForm && !webviewSupported && (
        <form
          // submit() checks the identifier and shows the bank's translated length limits.
          noValidate
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault()
            void submit()
          }}
        >
          <Card size="sm">
            <CardContent className="space-y-4">
              <fieldset className="space-y-2">
                <legend className="text-sm font-medium">{t("sync.bnp.brand")}</legend>
                <div className="flex flex-wrap gap-4">
                  {BRANDS.map((value) => (
                    <label key={value} className="flex items-center gap-2 text-sm">
                      <input
                        type="radio"
                        name="bnp-brand"
                        value={value}
                        checked={brand === value}
                        onChange={() => setBrand(value)}
                        className="size-4 accent-primary"
                      />
                      {t(`sync.bnp.brands.${value}`)}
                    </label>
                  ))}
                </div>
              </fieldset>
              <ConnectorField
                id="bnp-customer-id" kind="text" format="digits" icon={Bank} label={t("sync.bnp.customerId")}
                minLength={MIN_IDENTIFIER} maxLength={MAX_IDENTIFIER} value={customerId} onChange={setCustomerId}
              />
              <ConnectorSubmit
                busy={pending} label={t("sync.bnp.connect")} busyLabel={t("sync.bnp.connecting")}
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
              <p className="text-sm">{t("sync.bnp.approvalPrompt")}</p>
              <p className="text-sm text-muted-foreground">{t("sync.bnp.approvalHint")}</p>
              <p className="text-sm text-muted-foreground">
                {t("sync.bnp.countdownLabel")}{" "}
                <span data-testid="bnp-countdown" className="tabular-nums font-medium">
                  {formatCountdown(secondsLeft)}
                </span>
              </p>
            </div>
            <ArrowsClockwise className="size-4 shrink-0 animate-spin text-muted-foreground" />
          </CardContent>
        </Card>
      )}

      {!connected && (authState === "AWAITING_CODE" || authState === "SENDING_CODE") && (
        <form
          onSubmit={(event) => {
            event.preventDefault()
            submitCode()
          }}
        >
          <Card size="sm">
            <CardContent className="space-y-3">
              <p className="text-sm">{t("sync.bnp.codePrompt")}</p>
              <p className="text-sm text-muted-foreground">{t("sync.bnp.codeHint")}</p>
              <ConnectorField
                id="bnp-code" kind="otp" label={t("sync.bnp.code")} minLength={4} maxLength={10}
                value={code} onChange={setCode} disabled={authState === "SENDING_CODE"}
              />
              <ConnectorSubmit
                busy={authState === "SENDING_CODE"} disabled={!CODE_PATTERN.test(code)}
                label={t("sync.bnp.sendCode")} busyLabel={t("sync.bnp.sendingCode")}
              />
            </CardContent>
          </Card>
        </form>
      )}

      <Dialog
        open={authState === "KEYPAD"}
        onOpenChange={(open) => {
          if (!open) cancelKeypad()
        }}
      >
        <DialogContent
          showCloseButton={false}
          className="sm:max-w-md"
          onInteractOutside={(event) => event.preventDefault()}
        >
          <DialogHeader>
            <DialogTitle>{t("sync.bnp.keypad.title")}</DialogTitle>
            <DialogDescription>{t("sync.bnp.keypad.description")}</DialogDescription>
          </DialogHeader>
          {pad && (
            <>
              {/* The ten shuffled keys: the member clicks the keys showing their own digits. Only the clicked positions leave this component. */}
              <div
                data-testid="bnp-keypad-grid"
                className="grid gap-2"
                style={{ gridTemplateColumns: `repeat(${pad.columns}, minmax(0, 1fr))` }}
              >
                {pad.keys.map((key, index) => (
                  <button
                    key={index}
                    type="button"
                    aria-label={t("sync.bnp.keypad.key", { position: index + 1 })}
                    className="flex aspect-square items-center justify-center rounded-lg border bg-background text-lg font-semibold hover:bg-muted"
                    onClick={() => pressTile(index)}
                  >
                    <span aria-hidden="true">{key}</span>
                  </button>
                ))}
              </div>
              <div className="flex items-center justify-between gap-3">
                <div
                  data-testid="bnp-keypad-dots"
                  role="img"
                  aria-label={t("sync.bnp.keypad.entered", { count: positions.length })}
                  className="flex min-h-4 flex-wrap items-center gap-1.5"
                >
                  {positions.map((_, index) => (
                    <span key={index} data-dot className="size-2.5 rounded-full bg-foreground" />
                  ))}
                </div>
                <p className="text-sm text-muted-foreground">
                  {t("sync.bnp.keypad.countdownLabel")}{" "}
                  <span data-testid="bnp-keypad-countdown" className="tabular-nums font-medium">
                    {formatCountdown(keypadSecondsLeft)}
                  </span>
                </p>
              </div>
              <DialogFooter className="gap-2">
                <Button type="button" variant="outline" onClick={cancelKeypad}>
                  {t("sync.bnp.keypad.cancel")}
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  disabled={positions.length === 0}
                  onClick={() => setPositions([])}
                >
                  {t("sync.bnp.keypad.clear")}
                </Button>
                <Button
                  type="button"
                  disabled={positions.length !== POSITIONS}
                  onClick={() => void validateKeypad()}
                >
                  {t("sync.bnp.keypad.validate")}
                </Button>
              </DialogFooter>
            </>
          )}
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={confirmingDisconnect}
        onOpenChange={(open) => {
          if (!open && !logout.isPending) setConfirmingDisconnect(false)
        }}
        title={t("sync.bnp.clearSession")}
        description={t("sync.bnp.disconnectConfirm")}
        confirmLabel={t("sync.bnp.disconnectConfirmAction")}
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
