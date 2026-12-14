import { useCallback, useEffect, useRef, useState } from "react"
import { NativeSelect } from '@/components/shared/NativeSelect'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { RemoteBrowserView } from '@/components/sync/RemoteBrowserView'
import { HEADER_PX } from '@/components/sync/remote-browser-viewport'
import { ReportConnectorIssueButton } from '@/components/sync/ReportConnectorIssueButton'
import type { ReactNode } from "react"
import type { UseMutationResult, UseQueryResult } from "@tanstack/react-query"
import {
  Warning,
  Lock,
  SignOut,
  ArrowsClockwise,
  ShieldCheck,
  DeviceMobile,
  type Icon as LucideIcon,
} from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card, CardContent } from "@/components/ui/card"
import { Checkbox } from "@/components/ui/checkbox"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { ConfirmDialog } from "@/components/shared/ConfirmDialog"
import { useProviderSession } from "@/features/sync/hooks"
import { sidecarProviders } from "@/features/sync/providers"
import type { Credentials, PanelProviderId, SecondFactor } from "@/features/sync/providers"
import { extractTypedErrorCode, SIDECAR_PROVIDER_TO_CONNECTOR_ID } from "@/lib/connector-report"
import { extractErrorMessage, getErrorCode, getErrorStatus } from "@/lib/errors"
import type { SidecarAuthInitResponse, SidecarSessionStatus } from "@/types/api"

/**
 * `AWAITING_APP` has no form: the provider pushes a notification to its mobile
 * app and the completion request simply stays open until the user approves it.
 * Only reachable when the panel declares {@link SidecarSessionPanelProps.appPush}.
 */
type AuthState =
  | "IDLE"
  | "AWAITING_OTP"
  | "AWAITING_APP"
  | "WEBVIEW_STARTING"
  | "WEBVIEW_WAITING"
  | "WEBVIEW_FETCHING"
  | "ERROR"

export interface SidecarWebviewActions {
  /** `remoteView: true` means the login runs in a remote browser the panel shows itself. */
  start: () => Promise<{ processId: string; status: string; remoteView?: boolean }>
  getStatus: (processId: string) => Promise<{ status: string; errorCode?: string }>
  cancel: (processId: string) => Promise<{ cancelled: boolean }>
}

/**
 * A single extra choice appended to the login form and merged into the
 * credentials the panel submits, keyed by `id`. AMEX is the only connector
 * that needs one today (SMS vs e-mail one-time code) -- kept generic rather
 * than AMEX-specific so a future connector with the same shape of need
 * doesn't require another one-off panel.
 */
export interface SidecarExtraField {
  id: string
  label: string
  options: { value: string; label: string }[]
  defaultValue: string
}

/**
 * A single optional or required text/numeric input appended to the login form
 * and merged into the initiate payload under `id` when non-empty (e.g.
 * Natixis Interépargne's optional company number for multi-company e-mails).
 */
export interface SidecarExtraInput {
  id: string
  label: string
  hint?: string
  inputMode?: "text" | "numeric"
  maxLength?: number
  digitsOnly?: boolean
  required?: boolean
}

/**
 * Backend error code -> `<prefix>.errors.<suffix>` translation suffix. The union
 * of every sidecar provider's error enum: a panel only ever sees the codes its
 * own backend enum can produce, so a suffix it has no translation for is
 * unreachable.
 */
const ERROR_MESSAGE_SUFFIXES: Record<string, string> = {
  INVALID_CREDENTIALS: "invalidCredentials",
  CAPTCHA_BLOCKED: "captchaBlocked",
  INVALID_OTP: "invalidCode",
  /** Sofidy names it MFA_INVALID: its code is a wrong or expired e-mail code. */
  MFA_INVALID: "invalidCode",
  /** Sofidy parks the login until the holder finishes their first visit. */
  FIRST_VISIT_PENDING: "firstVisitPending",
  /** No e-mail on the account, so no code can be sent to it. */
  EMAIL_UNREACHABLE: "emailUnreachable",
  ACCOUNT_INACTIVE: "accountInactive",
  /** Sofidy arms a brute-force counter of its own; the fix is to wait. */
  RATE_LIMITED: "tooManyAttempts",
  APP_VALIDATION_TIMEOUT: "appValidationTimeout",
  /** The confirmation was refused in the bank's app (Crédit Mutuel Épargne Salariale). */
  APP_VALIDATION_CANCELLED: "appValidationCancelled",
  /** The site parks the login on a step only the holder can complete on its website. */
  ACTION_REQUIRED: "actionRequired",
  /** The site asked for a second factor the connector does not drive (Digipass, Safetrans). */
  MFA_TYPE_UNSUPPORTED: "mfaTypeUnsupported",
  SAFEKEY_TIMEOUT: "appValidationTimeout",
  AUTH_ATTEMPT_EXPIRED: "authAttemptExpired",
  SESSION_EXPIRED: "sessionExpired",
  /** Only reachable by a provider whose login can see more than one contract. */
  MULTIPLE_CONTRACTS: "multipleContracts",
  PORTFOLIO_INCOMPLETE: "portfolioIncomplete",
  UPSTREAM_FORMAT_CHANGED: "formatChanged",
  INVALID_DATA: "invalidData",
  UPSTREAM_UNAVAILABLE: "serverError",
  INTERNAL_ERROR: "serverError",
}

/**
 * How long the panel keeps polling the session once a mobile confirmation's
 * completion request is lost: the backend's own confirmation window (120 s)
 * plus the time to import.
 */
const LOST_CONFIRMATION_WAIT_MS = 150_000
const LOST_CONFIRMATION_POLL_MS = 3_000
const WEBVIEW_POLL_MS = 1_500
/** Consecutive status polls that may fail on a network error or a 502/503/504 before the login is given up. */
const WEBVIEW_MAX_TRANSIENT_FAILURES = 5

/** No response at all (network), or a gateway answer: the attempt itself may be fine. */
function isTransientStatusError(httpStatus: number | undefined): boolean {
  return httpStatus === undefined || httpStatus === 502 || httpStatus === 503 || httpStatus === 504
}

/**
 * The completion request got no answer from the backend: iOS drops it while
 * Safari sits in the background, which is exactly when the user is approving
 * the push in the bank's app. The backend carries on regardless.
 */
function isLostRequest(value: unknown) {
  const httpStatus = getErrorStatus(value)
  return httpStatus === undefined || httpStatus === 502 || httpStatus === 504
}

export interface SidecarSessionPanelProps {
  /** Entry of `sidecarProviders` whose session this panel drives. */
  provider: PanelProviderId
  /** i18n namespace holding the panel's copy, e.g. `sync.amundi`. */
  translationPrefix: string
  /** Prefix for the form control ids, e.g. `amundi` -> `amundi-login`. */
  fieldIdPrefix: string
  /** Icon shown next to the login field — the provider's own metaphor. */
  loginIcon: LucideIcon
  /** Whether the provider can answer the second factor with a mobile app push. */
  appPush?: boolean
  /**
   * The sidecar keeps the attempt after a wrong SMS code (Crédit Mutuel Épargne Salariale), so
   * the panel stays on the code form for another try instead of starting over.
   */
  otpRetryable?: boolean
  /** The exact length of the provider's code, when it has one: a shorter code cannot be sent. */
  otpLength?: number
  /** An extra login-form choice merged into the initiate payload (e.g. AMEX's SMS/e-mail pick). */
  extraField?: SidecarExtraField
  /** An extra login-form input merged into the initiate payload when non-empty (e.g. Natixis company number). */
  extraInput?: SidecarExtraInput
  /**
   * Offers the opt-in "remember my credentials" checkbox (CORUM), sent as `remember` with the
   * login, and says in the status card when the status reports `credentialsRemembered`.
   * Unticked by default: nothing is stored unless the user asks.
   */
  rememberCredentials?: boolean
  /**
   * A provider whose table entry has a `reconnect` logs in again from the
   * credentials stored at the last login. It is offered while the status reports
   * `canReconnect`; the second factor then runs as after a typed login, with the
   * user there to approve it. This starts that reconnect as soon as the status
   * allows it, once.
   */
  autoReconnect?: boolean
  /** Called once the auto-reconnect has been considered, whether it started or not. */
  onAutoReconnectStarted?: () => void
  onConnected?: () => void
  recoveryAction?: { label: string; busyLabel: string; description: string; busy: boolean; onRun: () => void }
  /**
   * Replaces the generic "sync succeeded" line once a sync has completed. The SCPI
   * panels use it to report what each fund became, so a sync that applied nothing
   * never reads as a plain success.
   */
  successSummary?: ReactNode
  /**
   * Picsou Desktop native OS WebView login actions. Activated only when the backend
   * advertises `status.webviewLoginSupported === true`.
   */
  webview?: SidecarWebviewActions
  /**
   * WebSocket path (process id appended) of the remote browser. When the start
   * result says `remoteView`, the waiting card shows it instead of a spinner.
   */
  remoteViewPath?: string
}

/**
 * Login + second factor + sync/disconnect for a browser-sidecar provider
 * (Amundi, Bourse Direct): the backend only queues the import, so the panel
 * polls the session status and surfaces a background failure the same way it
 * surfaces a failed request.
 */
export function SidecarSessionPanel({
  provider,
  translationPrefix,
  fieldIdPrefix,
  loginIcon: LoginIcon,
  appPush = false,
  otpRetryable = false,
  otpLength,
  extraField,
  extraInput,
  rememberCredentials = false,
  autoReconnect = false,
  onAutoReconnectStarted,
  onConnected,
  recoveryAction,
  successSummary,
  webview,
  remoteViewPath,
}: SidecarSessionPanelProps) {
  const { t } = useTranslation()
  const [authState, setAuthState] = useState<AuthState>("IDLE")
  const [login, setLogin] = useState("")
  const [password, setPassword] = useState("")
  const [code, setCode] = useState("")
  const [extraValue, setExtraValue] = useState(extraField?.defaultValue ?? "")
  const [extraInputValue, setExtraInputValue] = useState("")
  const [remember, setRemember] = useState(false)
  const [processId, setProcessId] = useState<string | null>(null)
  const [webviewProcessId, setWebviewProcessId] = useState<string | null>(null)
  const [webviewRemoteView, setWebviewRemoteView] = useState(false)
  const [error, setErrorState] = useState<string | null>(null)
  const [errorCode, setErrorCode] = useState<string | null>(null)
  const setError = useCallback((message: string | null, code?: string | null) => {
    setErrorState(message)
    setErrorCode(message ? (code ?? null) : null)
  }, [])
  const [lostConfirmationAt, setLostConfirmationAt] = useState<number | null>(null)
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  const webviewSubmitting = useRef(false)
  const notifyConnectedOnSuccess = useRef(false)
  const autoReconnectHandled = useRef(false)

  const session = useProviderSession(provider)
  const status = session.status as UseQueryResult<SidecarSessionStatus>
  const initiate = session.initiate as UseMutationResult<SidecarAuthInitResponse, Error, Credentials>
  const { reconnect, clear: logout } = session
  const complete = session.complete as UseMutationResult<SidecarSessionStatus, Error, SecondFactor>
  const sync = session.sync as UseMutationResult<SidecarSessionStatus, Error, void>
  const { mutate: completeMutate } = complete

  const key = (suffix: string) => `${translationPrefix}.${suffix}`

  const messageForCode = (value: string | null | undefined) => {
    const suffix = value ? ERROR_MESSAGE_SUFFIXES[value] : undefined
    return suffix ? t(key(`errors.${suffix}`)) : null
  }

  const formatError = (value: unknown) => {
    const httpStatus = getErrorStatus(value)
    if (httpStatus === 429) return t(key("errors.tooManyAttempts"))
    const codedMessage = messageForCode(getErrorCode(value))
    if (codedMessage) return codedMessage
    return extractErrorMessage(value, t(key("errors.serverError")))
  }

  const resetAuth = () => {
    setAuthState("IDLE")
    setProcessId(null)
    setWebviewProcessId(null)
    setWebviewRemoteView(false)
    setCode("")
    setLostConfirmationAt(null)
  }

  const submitSecondFactor = (id: string, otp?: string) => {
    setError(null)
    completeMutate(
      { processId: id, code: otp },
      {
        onSuccess: (result) => {
          notifyConnectedOnSuccess.current = true
          resetAuth()
          setLogin("")
          setPassword("")
          setExtraInputValue("")
          if (result.syncStatus === "SUCCESS") {
            notifyConnectedOnSuccess.current = false
            onConnected?.()
          } else {
            void status.refetch()
          }
        },
        onError: (value) => {
          if (appPush && otp === undefined && isLostRequest(value)) {
            // Keep the waiting card: the session status tells whether it went through.
            setLostConfirmationAt(Date.now())
            return
          }
          setError(formatError(value), extractTypedErrorCode(value))
          setCode("")
          if (otpRetryable && getErrorCode(value) === "INVALID_OTP") {
            setAuthState("AWAITING_OTP")
            return
          }
          setAuthState("ERROR")
          setProcessId(null)
        },
      }
    )
  }

  /** What follows a login request, typed or from stored credentials: a second factor, or a session. */
  const handleInitResult = (result: SidecarAuthInitResponse) => {
    setPassword("")
    if (result.mfaRequired) {
      if (!result.processId) {
        setError(t(key("errors.formatChanged")), "UPSTREAM_FORMAT_CHANGED")
        setAuthState("ERROR")
        return
      }
      setProcessId(result.processId)
      if (appPush && result.mfaType === "APP_PUSH") {
        // Nothing to type: hold the completion request open
        // while the user approves the push on their phone.
        setAuthState("AWAITING_APP")
        submitSecondFactor(result.processId)
        return
      }
      setAuthState("AWAITING_OTP")
      return
    }
    notifyConnectedOnSuccess.current = true
    setLogin("")
    setExtraInputValue("")
    setAuthState("IDLE")
    void status.refetch()
  }

  const handleInitError = (value: unknown) => {
    setPassword("")
    setError(formatError(value), extractTypedErrorCode(value))
    setAuthState("ERROR")
  }

  const startReconnect = () => {
    reconnect.mutate(undefined, { onSuccess: handleInitResult, onError: handleInitError })
  }

  const connected = status.data?.isActive === true
  if (confirmingDisconnect && !connected && !logout.isPending) {
    setConfirmingDisconnect(false)
  }
  const webviewSupported = webview !== undefined && status.data?.webviewLoginSupported === true
  const sessionExpired = status.data?.lastSyncError === "SESSION_EXPIRED"
  const canReconnect = "reconnect" in sidecarProviders[provider] && status.data?.canReconnect === true
  const syncStatus = status.data?.syncStatus ?? "IDLE"
  const isSyncing = syncStatus === "QUEUED" || syncStatus === "RUNNING"
  const requestingSync = sync.isPending || isSyncing
  const webviewInProgress =
    authState === "WEBVIEW_WAITING" || authState === "WEBVIEW_FETCHING"
  const webviewPending = authState === "WEBVIEW_STARTING"
  // Still mounted while FETCHING: a 401 from AMEX's member API sends the attempt back to
  // WAITING_LOGIN, and unmounting the view would drop and reopen the VNC connection for nothing.
  const showRemoteView = webviewInProgress && webviewRemoteView && remoteViewPath !== undefined
  const backgroundError =
    syncStatus === "FAILED"
      ? (messageForCode(status.data?.lastSyncError) ??
        t(key("errors.serverError")))
      : null
  const statusError = status.isError ? formatError(status.error) : null
  const visibleError = error ?? backgroundError ?? statusError
  const visibleErrorCode = error
    ? errorCode
    : backgroundError
      ? (status.data?.lastSyncError ?? null)
      : statusError
        ? extractTypedErrorCode(status.error)
        : null

  const { refetch: refetchStatus } = status

  useEffect(() => {
    if (!webview || !webviewProcessId) return
    if (authState !== "WEBVIEW_WAITING" && authState !== "WEBVIEW_FETCHING") return
    let cancelled = false
    let inFlight = false
    let transientFailures = 0
    const timer = setInterval(() => {
      if (inFlight) return
      inFlight = true
      void webview
        .getStatus(webviewProcessId)
        .then((res) => {
          if (cancelled) return
          transientFailures = 0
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
            const suffix = res.errorCode ? ERROR_MESSAGE_SUFFIXES[res.errorCode] : undefined
            setError(
              suffix ? t(`${translationPrefix}.errors.${suffix}`) : t(`${translationPrefix}.errors.serverError`),
              res.errorCode ?? null,
            )
            setAuthState("ERROR")
          }
        })
        .catch((value) => {
          if (cancelled) return
          const httpStatus = getErrorStatus(value)
          // A gateway hiccup or a dropped request: the attempt is still alive on the sidecar.
          // Keep the process id (and the remote view) and poll again; a terminal error follows below.
          if (isTransientStatusError(httpStatus) && (transientFailures += 1) <= WEBVIEW_MAX_TRANSIENT_FAILURES) return
          cancelled = true
          clearInterval(timer)
          setWebviewProcessId(null)
          if (httpStatus === 429) {
            setError(t(`${translationPrefix}.errors.tooManyAttempts`), "RATE_LIMITED")
          } else {
            const code = getErrorCode(value)
            const suffix = code ? ERROR_MESSAGE_SUFFIXES[code] : undefined
            setError(
              suffix
                ? t(`${translationPrefix}.errors.${suffix}`)
                : extractErrorMessage(value, t(`${translationPrefix}.errors.serverError`)),
              extractTypedErrorCode(value),
            )
          }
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
  }, [authState, refetchStatus, setError, t, translationPrefix, webview, webviewProcessId])

  const startWebviewLogin = async () => {
    if (!webview || webviewSubmitting.current) return
    webviewSubmitting.current = true
    notifyConnectedOnSuccess.current = false
    setError(null)
    setAuthState("WEBVIEW_STARTING")
    try {
      const result = await webview.start()
      if (!result.processId) {
        setError(t(key("errors.serverError")), "INTERNAL_ERROR")
        setAuthState("ERROR")
        return
      }
      setWebviewProcessId(result.processId)
      setWebviewRemoteView(result.remoteView === true)
      setAuthState("WEBVIEW_WAITING")
    } catch (value) {
      setError(formatError(value), extractTypedErrorCode(value))
      setAuthState("ERROR")
    } finally {
      webviewSubmitting.current = false
    }
  }

  const cancelWebviewLogin = () => {
    const pid = webviewProcessId
    setWebviewProcessId(null)
    setWebviewRemoteView(false)
    setError(null)
    setAuthState("IDLE")
    if (pid && webview) {
      void webview.cancel(pid).catch(() => {
        // Best effort: window may already be closed.
      })
    }
  }
  useEffect(() => {
    if (lostConfirmationAt === null) return
    const timer = setInterval(() => {
      if (Date.now() - lostConfirmationAt >= LOST_CONFIRMATION_WAIT_MS) {
        setLostConfirmationAt(null)
        setError(t(`${translationPrefix}.errors.appValidationTimeout`), "APP_VALIDATION_TIMEOUT")
        setAuthState("ERROR")
        setProcessId(null)
        return
      }
      void refetchStatus().then(({ data }) => {
        if (!data?.isActive) return
        setLostConfirmationAt(null)
        setAuthState("IDLE")
        setProcessId(null)
        setLogin("")
        setPassword("")
        setExtraInputValue("")
        if (data.syncStatus === "SUCCESS") onConnected?.()
        else notifyConnectedOnSuccess.current = true
      })
    }, LOST_CONFIRMATION_POLL_MS)
    return () => clearInterval(timer)
  }, [lostConfirmationAt, onConnected, refetchStatus, setError, t, translationPrefix])

  useEffect(() => {
    if (!autoReconnect || autoReconnectHandled.current || status.isLoading) return
    autoReconnectHandled.current = true
    onAutoReconnectStarted?.()
    if (!connected && canReconnect && authState === "IDLE") startReconnect()
    // startReconnect is a fresh closure every render; the ref makes this run once.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoReconnect, status.isLoading, connected, canReconnect, authState, onAutoReconnectStarted])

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
            {connected ? t(key("sessionActive")) : t(key("noSession"))}
          </Badge>
          <p className="mt-2 text-sm text-muted-foreground">
            {t(key("scope"))}
          </p>
          {connected && rememberCredentials && status.data?.credentialsRemembered === true && (
            <p className="mt-2 text-sm text-muted-foreground">
              {t(key("credentialsRemembered"))}
            </p>
          )}
          {isSyncing && (
            <p className="mt-2 text-sm text-muted-foreground">
              {syncStatus === "QUEUED" ? t(key("queued")) : t(key("syncing"))}
            </p>
          )}
          {syncStatus === "SUCCESS" && status.data?.lastSyncCompletedAt && (
            successSummary ?? (
              <p className="mt-2 text-sm text-emerald-700 dark:text-emerald-400">
                {t(key("syncSuccess"))}
              </p>
            )
          )}
        </CardContent>
      </Card>

      {visibleError && (
        <Card size="sm" className="border-destructive/30">
          <CardContent className="flex flex-wrap items-center gap-3">
            <Warning className="size-5 shrink-0 text-destructive" />
            <p className="min-w-0 flex-1 text-sm text-destructive">{visibleError}</p>
            <ReportConnectorIssueButton
              connectorId={SIDECAR_PROVIDER_TO_CONNECTOR_ID[provider]}
              errorCode={visibleErrorCode}
            />
            {(error || statusError) && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  setError(null)
                  resetAuth()
                  if (statusError) void status.refetch()
                }}
              >
                {t("common.retry")}
              </Button>
            )}
          </CardContent>
        </Card>
      )}

      {connected && recoveryAction && (
        <Card size="sm" className="border-border/60">
          <CardContent className="flex flex-col gap-2 sm:flex-row sm:items-center">
            <p className="flex-1 text-sm text-muted-foreground">{recoveryAction.description}</p>
            <Button variant="outline" size="sm" disabled={recoveryAction.busy || requestingSync} onClick={recoveryAction.onRun}>
              {recoveryAction.busy ? recoveryAction.busyLabel : recoveryAction.label}
            </Button>
          </CardContent>
        </Card>
      )}

      {connected && (
        <div className="flex flex-wrap gap-3">
          <Button
            onClick={() => {
              setError(null)
              sync.mutate(undefined, {
                onError: (value) => setError(formatError(value), extractTypedErrorCode(value)),
              })
            }}
            disabled={requestingSync}
          >
            <ArrowsClockwise
              className={requestingSync ? "animate-spin" : undefined}
            />
            {requestingSync ? t(key("syncing")) : t(key("sync"))}
          </Button>
          <Button
            type="button"
            variant="destructive"
            onClick={() => setConfirmingDisconnect(true)}
            disabled={logout.isPending}
          >
            <SignOut aria-hidden="true" />
            {t(key("clearSession"))}
          </Button>
        </div>
      )}

      <ConfirmDialog
        open={confirmingDisconnect}
        onOpenChange={(open) => {
          if (!open && !logout.isPending) setConfirmingDisconnect(false)
        }}
        title={t(key("clearSession"))}
        description={t("sync.disconnectSessionConfirm")}
        confirmLabel={t(key("clearSession"))}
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

      {!connected && webviewSupported && !webviewInProgress && (
        <Card size="sm">
          <CardContent className="space-y-4">
            <p className="text-sm text-muted-foreground">{t(key("webview.hint"))}</p>
            <Button type="button" disabled={webviewPending} onClick={() => void startWebviewLogin()}>
              {webviewPending ? <ArrowsClockwise className="animate-spin" /> : <LoginIcon />}
              {webviewPending
                ? t(key("connecting"))
                : sessionExpired
                  ? t(key("webview.reconnect"))
                  : t(key("webview.connect"))}
            </Button>
          </CardContent>
        </Card>
      )}

      {!connected && webviewInProgress && showRemoteView && webviewProcessId && remoteViewPath && (
        // Full window, not a card: the remote page is drawn at 1:1 on a phone and on a desktop.
        // A nested Radix dialog, so it stacks on the "Add account" dialog's focus trap.
        <DialogPrimitive.Root open>
          <DialogPrimitive.Portal>
            <DialogPrimitive.Content
              aria-describedby={undefined}
              onEscapeKeyDown={(event) => event.preventDefault()}
              className="fixed inset-0 z-50 flex flex-col bg-background"
            >
              <div
                className="flex shrink-0 items-center justify-between gap-3 border-b border-border/60 px-3"
                style={{ height: HEADER_PX }}
              >
                <DialogPrimitive.Title className="truncate font-heading text-sm font-medium">
                  {t(key("webview.remoteWaiting"))}
                </DialogPrimitive.Title>
                <Button type="button" variant="outline" size="sm" onClick={cancelWebviewLogin}>
                  {t("common.cancel")}
                </Button>
              </div>
              <RemoteBrowserView processId={webviewProcessId} wsPath={remoteViewPath} />
            </DialogPrimitive.Content>
          </DialogPrimitive.Portal>
        </DialogPrimitive.Root>
      )}

      {!connected && webviewInProgress && !showRemoteView && (
        <Card size="sm">
          <CardContent className="flex items-center gap-3">
            <ArrowsClockwise className="size-5 shrink-0 animate-spin text-muted-foreground" />
            <div className="flex-1 space-y-1">
              <p className="text-sm">
                {authState === "WEBVIEW_FETCHING"
                  ? t(key("webview.fetching"))
                  : t(key("webview.waiting"))}
              </p>
              {authState === "WEBVIEW_WAITING" && (
                <p className="text-sm text-muted-foreground">{t(key("webview.waitingHint"))}</p>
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

      {!connected && !webviewSupported && authState === "IDLE" && canReconnect && (
        <Card size="sm">
          <CardContent className="flex flex-col gap-3 sm:flex-row sm:items-center">
            <p className="flex-1 text-sm text-muted-foreground">{t(key("reconnectHint"))}</p>
            <Button
              disabled={reconnect.isPending}
              onClick={() => {
                setError(null)
                startReconnect()
              }}
            >
              <ArrowsClockwise className={reconnect.isPending ? "animate-spin" : undefined} />
              {reconnect.isPending ? t(key("connecting")) : t(key("reconnect"))}
            </Button>
          </CardContent>
        </Card>
      )}

      {!connected && !webviewSupported && authState === "IDLE" && (
        <form
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault()
            setError(null)
            initiate.mutate(
              {
                login,
                password,
                ...(extraField ? { [extraField.id]: extraValue } : {}),
                ...(extraInput && extraInputValue.trim()
                  ? { [extraInput.id]: extraInputValue.trim() }
                  : {}),
                ...(rememberCredentials ? { remember } : {}),
              },
              { onSuccess: handleInitResult, onError: handleInitError }
            )
          }}
        >
          <Card size="sm">
            <CardContent className="space-y-4">
              <div className="space-y-2">
                <Label htmlFor={`${fieldIdPrefix}-login`}>
                  <LoginIcon className="mr-1 inline-block size-4" />
                  {t(key("login"))}
                </Label>
                <Input
                  id={`${fieldIdPrefix}-login`}
                  autoComplete="username"
                  value={login}
                  onChange={(event) => setLogin(event.target.value)}
                  required
                />
              </div>
              <div className="space-y-2">
                <Label htmlFor={`${fieldIdPrefix}-password`}>
                  <Lock className="mr-1 inline-block size-4" />
                  {t(key("password"))}
                </Label>
                <Input
                  id={`${fieldIdPrefix}-password`}
                  type="password"
                  autoComplete="current-password"
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                  required
                />
              </div>
              {extraField && (
                <div className="space-y-2">
                  <Label htmlFor={`${fieldIdPrefix}-${extraField.id}`}>
                    {extraField.label}
                  </Label>
                  <NativeSelect
                    id={`${fieldIdPrefix}-${extraField.id}`}
                    className="border-input flex h-10 w-full rounded-lg border bg-input/20 px-3.5 py-2 text-sm"
                    value={extraValue}
                    onChange={(event) => setExtraValue(event.target.value)}
                  >
                    {extraField.options.map((option) => (
                      <option key={option.value} value={option.value}>
                        {option.label}
                      </option>
                    ))}
                  </NativeSelect>
                </div>
              )}
              {extraInput && (
                <div className="space-y-2">
                  <Label htmlFor={`${fieldIdPrefix}-${extraInput.id}`}>
                    {extraInput.label}
                  </Label>
                  <Input
                    id={`${fieldIdPrefix}-${extraInput.id}`}
                    inputMode={extraInput.inputMode}
                    autoComplete="off"
                    maxLength={extraInput.maxLength}
                    value={extraInputValue}
                    onChange={(event) => {
                      const raw = event.target.value
                      setExtraInputValue(extraInput.digitsOnly ? raw.replace(/\D/g, "") : raw)
                    }}
                    required={extraInput.required}
                  />
                  {extraInput.hint && (
                    <p className="text-sm text-muted-foreground">{extraInput.hint}</p>
                  )}
                </div>
              )}
              {rememberCredentials && (
                <label className="flex cursor-pointer items-center gap-2">
                  <Checkbox
                    id={`${fieldIdPrefix}-remember`}
                    checked={remember}
                    onCheckedChange={(checked) => setRemember(checked === true)}
                    disabled={initiate.isPending}
                  />
                  <span className="text-sm text-muted-foreground">{t(key("remember"))}</span>
                </label>
              )}
              <Button type="submit" disabled={initiate.isPending}>
                {initiate.isPending && <ArrowsClockwise className="animate-spin" />}
                {initiate.isPending
                  ? t(key("connecting"))
                  : t(key("connect"))}
              </Button>
            </CardContent>
          </Card>
        </form>
      )}

      {!connected && authState === "AWAITING_APP" && (
        <Card size="sm">
          <CardContent className="flex items-center gap-3">
            <DeviceMobile className="size-5 shrink-0 text-muted-foreground" />
            <div className="flex-1 space-y-1">
              <p className="text-sm">{t(key("appValidationPrompt"))}</p>
              <p className="text-sm text-muted-foreground">
                {t(key("appValidationHint"))}
              </p>
            </div>
            <ArrowsClockwise className="size-4 shrink-0 animate-spin text-muted-foreground" />
          </CardContent>
        </Card>
      )}

      {!connected && authState === "AWAITING_OTP" && (
        <form
          onSubmit={(event) => {
            event.preventDefault()
            if (!processId) return
            submitSecondFactor(processId, code)
          }}
        >
          <Card size="sm">
            <CardContent className="space-y-4">
              <p className="text-sm text-muted-foreground">
                {t(key("otpPrompt"))}
              </p>
              <div className="space-y-2">
                <Label htmlFor={`${fieldIdPrefix}-otp`}>
                  <ShieldCheck className="mr-1 inline-block size-4" />
                  {t(key("otpCode"))}
                </Label>
                <Input
                  id={`${fieldIdPrefix}-otp`}
                  inputMode="numeric"
                  autoComplete="one-time-code"
                  pattern={`[0-9]{${otpLength ?? "4,10"}}`}
                  maxLength={otpLength ?? 10}
                  value={code}
                  onChange={(event) =>
                    setCode(event.target.value.replace(/\D/g, ""))
                  }
                  required
                />
              </div>
              <Button
                type="submit"
                disabled={complete.isPending || code.length < (otpLength ?? 4)}
              >
                {complete.isPending && <ArrowsClockwise className="animate-spin" />}
                {complete.isPending
                  ? t(key("validating"))
                  : t(key("validate"))}
              </Button>
            </CardContent>
          </Card>
        </form>
      )}
    </div>
  )
}
