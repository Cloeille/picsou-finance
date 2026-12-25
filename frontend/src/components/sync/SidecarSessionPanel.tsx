import { useEffect, useRef, useState } from "react"
import { Button } from "@astryxdesign/core/Button"
import { CheckboxInput } from "@astryxdesign/core/CheckboxInput"
import { Field } from "@astryxdesign/core/Field"
import { Icon } from "@astryxdesign/core/Icon"
import { SegmentedControl, SegmentedControlItem } from "@astryxdesign/core/SegmentedControl"
import { Text } from "@astryxdesign/core/Text"
import { RemoteLoginDialog } from '@/components/sync/RemoteLoginDialog'
import { ConnectorErrorCard } from './ConnectorDiagnostic'
import type { ReactNode } from "react"
import type { UseMutationResult, UseQueryResult } from "@tanstack/react-query"
import {
  ArrowsClockwise,
  DeviceMobile,
  type Icon as LucideIcon,
} from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import {
  ConnectorField, ConnectorNote, ConnectorSection, ConnectorSessionActions, ConnectorStatus, ConnectorSubmit,
  ConnectorWaiting,
} from "./ConnectorControls"
import { ConfirmDialog } from "@/components/shared/ConfirmDialog"
import { useProviderSession } from "@/features/sync/hooks"
import { panelFields, sidecarProviders } from "@/features/sync/providers"
import type { Credentials, PanelProviderId, SecondFactor } from "@/features/sync/providers"
import { extractTypedErrorCode, SIDECAR_PROVIDER_TO_CONNECTOR_ID } from "@/lib/connector-report"
import { useSidecarErrors, isLostRequest } from "@/features/sync/sidecar-errors"
import { getErrorStatus } from "@/lib/errors"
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
 * credentials the panel submits, keyed by `id` (for example CIC or Crédit Mutuel).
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
  maxLength?: number
  digitsOnly?: boolean
  required?: boolean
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
  /** Says that nobody has run this connector on a real account yet (CONTRIBUTING.md, rule 9). */
  unverified?: boolean
  /** An extra login-form choice merged into the initiate payload. */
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
   * Shows a bank terms-of-use warning above the submit action and requires the member to tick a
   * confirmation checkbox before the sign-in request can be sent.
   */
  termsConfirmation?: boolean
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
  unverified = false,
  extraField,
  extraInput,
  rememberCredentials = false,
  termsConfirmation = false,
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
  const [planChoices, setPlanChoices] = useState<Record<number, string>>({})
  const [remember, setRemember] = useState(false)
  const [termsConfirmed, setTermsConfirmed] = useState(false)
  const [processId, setProcessId] = useState<string | null>(null)
  const [webviewProcessId, setWebviewProcessId] = useState<string | null>(null)
  const [webviewRemoteView, setWebviewRemoteView] = useState(false)
  const [lostConfirmationAt, setLostConfirmationAt] = useState<number | null>(null)
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  const webviewSubmitting = useRef(false)
  const notifyConnectedOnSuccess = useRef(false)
  const autoReconnectHandled = useRef(false)

  const fields = panelFields[provider]
  const loginDigits = "loginDigits" in fields ? fields.loginDigits : undefined
  const [minCode, maxCode] = "otp" in fields ? fields.otp : [4, 10]
  const session = useProviderSession(provider)
  const status = session.status as UseQueryResult<SidecarSessionStatus>
  const earlierPlans = status.data?.legacyAccounts ?? []
  const initiate = session.initiate as UseMutationResult<SidecarAuthInitResponse, Error, Credentials>
  const { reconnect, clear: logout } = session
  const complete = session.complete as UseMutationResult<SidecarSessionStatus, Error, SecondFactor>
  const sync = session.sync as UseMutationResult<SidecarSessionStatus, Error, void>
  const { mutate: completeMutate } = complete

  const key = (suffix: string) => `${translationPrefix}.${suffix}`

  const {
    error, setError, messageForCode, formatSyncError, formatError,
    statusError, visibleError, visibleErrorCode, canReportError,
  } = useSidecarErrors(translationPrefix, status)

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
          if (otpRetryable && extractTypedErrorCode(value) === "INVALID_OTP") {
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
    setPlanChoices({})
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
            setError(messageForCode(res.errorCode), res.errorCode)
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
  }, [authState, formatError, messageForCode, refetchStatus, setError, webview, webviewProcessId])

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
    // eslint-disable-next-line react-hooks/exhaustive-deps -- startReconnect is a fresh closure every render; the ref makes this run once
  }, [autoReconnect, status.isLoading, connected, canReconnect, authState, onAutoReconnectStarted])

  useEffect(() => {
    if (syncStatus !== "SUCCESS" || !notifyConnectedOnSuccess.current) return
    notifyConnectedOnSuccess.current = false
    onConnected?.()
  }, [onConnected, syncStatus])

  if (status.isLoading) return <Text type="supporting" color="secondary">{t("common.loading")}</Text>

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus
        connected={connected}
        activeLabel={t(key("sessionActive"))}
        scope={t(key("scope"))}
        unverified={unverified}
      >
        {connected && rememberCredentials && status.data?.credentialsRemembered === true && (
          <ConnectorNote>{t(key("credentialsRemembered"))}</ConnectorNote>
        )}
        {isSyncing && (
          <ConnectorNote>{syncStatus === "QUEUED" ? t(key("queued")) : t(key("syncing"))}</ConnectorNote>
        )}
        {syncStatus === "SUCCESS" && status.data?.lastSyncCompletedAt && (
          successSummary ?? <ConnectorNote tone="success">{t(key("syncSuccess"))}</ConnectorNote>
        )}
      </ConnectorStatus>

      {visibleError && (
        <ConnectorErrorCard
          message={visibleError}
          code={visibleErrorCode}
          connectorId={canReportError ? SIDECAR_PROVIDER_TO_CONNECTOR_ID[provider] : undefined}
          onRetry={error || statusError ? () => {
            setError(null)
            resetAuth()
            if (statusError) void status.refetch()
          } : undefined}
        />
      )}

      {connected && recoveryAction && (
        <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
          <Text type="supporting" color="secondary">{recoveryAction.description}</Text>
          <div className="flex shrink-0">
            <Button
              type="button"
              label={recoveryAction.busy ? recoveryAction.busyLabel : recoveryAction.label}
              variant="secondary"
              size="sm"
              isLoading={recoveryAction.busy}
              isDisabled={requestingSync}
              onClick={recoveryAction.onRun}
            />
          </div>
        </div>
      )}

      {connected && (
        <ConnectorSessionActions
          translationPrefix={translationPrefix}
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
        <ConnectorSection>
          <Text type="supporting" color="secondary">{t(key("webview.hint"))}</Text>
          <div className="flex">
            <Button
              type="button"
              label={webviewPending
                ? t(key("connecting"))
                : sessionExpired
                  ? t(key("webview.reconnect"))
                  : t(key("webview.connect"))}
              icon={<Icon icon={LoginIcon} />}
              variant="primary"
              isLoading={webviewPending}
              onClick={() => void startWebviewLogin()}
            />
          </div>
        </ConnectorSection>
      )}

      {!connected && webviewInProgress && showRemoteView && webviewProcessId && remoteViewPath && (
        <RemoteLoginDialog
          processId={webviewProcessId}
          wsPath={remoteViewPath}
          title={t(key("webview.remoteWaiting"))}
          onCancel={cancelWebviewLogin}
        />
      )}

      {!connected && webviewInProgress && !showRemoteView && (
        <ConnectorWaiting
          title={authState === "WEBVIEW_FETCHING" ? t(key("webview.fetching")) : t(key("webview.waiting"))}
          hint={authState === "WEBVIEW_WAITING" ? t(key("webview.waitingHint")) : undefined}
          action={authState === "WEBVIEW_WAITING" && (
            <Button type="button" label={t("common.cancel")} variant="secondary" size="sm" onClick={cancelWebviewLogin} />
          )}
        />
      )}

      {!connected && !webviewSupported && authState === "IDLE" && canReconnect && (
        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <Text type="supporting" color="secondary">{t(key("reconnectHint"))}</Text>
          <div className="flex shrink-0">
            {/* Secondary: the sign-in form below keeps the screen's one primary action. */}
            <Button
              type="button"
              label={reconnect.isPending ? t(key("connecting")) : t(key("reconnect"))}
              icon={<Icon icon={ArrowsClockwise} />}
              variant="secondary"
              isLoading={reconnect.isPending}
              onClick={() => {
                setError(null)
                startReconnect()
              }}
            />
          </div>
        </div>
      )}

      {!connected && !webviewSupported && authState === "IDLE" && (
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault()
            if (termsConfirmation && !termsConfirmed) {
              setError(t(key("termsRequired")))
              return
            }
            setError(null)
            if (earlierPlans.some(({ id }) => !planChoices[id])) {
              setError(t(key("chooseLogin")))
              return
            }
            initiate.mutate(
              {
                login,
                ...(earlierPlans.length > 0 && {
                  legacyAccounts: earlierPlans.map(({ id }) => ({ id, sameLogin: planChoices[id] === "same" })),
                }),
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
          {extraField && (
            // A brand to pick, as the BNP panel's: two or three named banks side by side.
            <Field
              label={extraField.label}
              inputID={`${fieldIdPrefix}-${extraField.id}`}
              labelID={`${fieldIdPrefix}-${extraField.id}-label`}
              isGroupLabel
            >
              <SegmentedControl
                id={`${fieldIdPrefix}-${extraField.id}`}
                label={extraField.label}
                value={extraValue}
                onChange={setExtraValue}
                layout="fill"
              >
                {extraField.options.map((option) => (
                  <SegmentedControlItem key={option.value} value={option.value} label={option.label} />
                ))}
              </SegmentedControl>
            </Field>
          )}
          <ConnectorField
            id={`${fieldIdPrefix}-login`} kind="login" icon={LoginIcon} label={t(key("login"))}
            format={loginDigits ? "digits" : undefined} minLength={loginDigits} maxLength={loginDigits}
            value={login} onChange={(value) => {
              setLogin(value)
              if (earlierPlans.length > 0) setPlanChoices({})
            }}
          />
          <ConnectorField
            id={`${fieldIdPrefix}-password`} kind="password" label={t(key("password"))}
            value={password} onChange={setPassword}
          />
          {earlierPlans.length > 0 && (
            <>
              <ConnectorNote>{t(key("legacyPrompt"))}</ConnectorNote>
              {earlierPlans.map(({ id, name, deleted }) => {
                const field = `${fieldIdPrefix}-plan-${id}`
                const label = deleted ? `${name} (${t(key("deleted"))})` : name
                return (
                  <Field key={id} label={label} inputID={field} labelID={`${field}-label`} isGroupLabel>
                    <SegmentedControl
                      id={field}
                      label={label}
                      value={planChoices[id] ?? ""}
                      onChange={(value) => {
                        setPlanChoices((choices) => ({ ...choices, [id]: value }))
                        setError(null)
                      }}
                      layout="fill"
                    >
                      <SegmentedControlItem value="same" label={t(key("sameLogin"))} />
                      <SegmentedControlItem value="other" label={t(key("otherLogin"))} />
                    </SegmentedControl>
                  </Field>
                )
              })}
            </>
          )}
          {extraInput && (
            <ConnectorField
              id={`${fieldIdPrefix}-${extraInput.id}`} kind="text" label={extraInput.label}
              format={extraInput.digitsOnly ? "digits" : undefined} maxLength={extraInput.maxLength}
              value={extraInputValue} onChange={setExtraInputValue}
              required={extraInput.required === true} hint={extraInput.hint}
            />
          )}
          {rememberCredentials && (
            <CheckboxInput
              id={`${fieldIdPrefix}-remember`}
              label={t(key("remember"))}
              value={remember}
              onChange={setRemember}
              isDisabled={initiate.isPending}
            />
          )}
          {termsConfirmation && (
            <div className="flex flex-col gap-3">
              <ConnectorNote>{t(key("termsWarning"))}</ConnectorNote>
              <CheckboxInput
                id={`${fieldIdPrefix}-terms`}
                label={t(key("termsConfirm"))}
                value={termsConfirmed}
                onChange={(checked) => {
                  setTermsConfirmed(checked)
                  if (checked) setError(null)
                }}
                isDisabled={initiate.isPending}
              />
            </div>
          )}
          <ConnectorSubmit
            busy={initiate.isPending} label={t(key("connect"))} busyLabel={t(key("connecting"))}
          />
        </form>
      )}

      {!connected && authState === "AWAITING_APP" && (
        <ConnectorWaiting icon={DeviceMobile} title={t(key("appValidationPrompt"))} hint={t(key("appValidationHint"))} />
      )}

      {!connected && authState === "AWAITING_OTP" && (
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault()
            if (!processId) return
            submitSecondFactor(processId, code)
          }}
        >
          <Text type="supporting" color="secondary">{t(key("otpPrompt"))}</Text>
          <ConnectorField
            id={`${fieldIdPrefix}-otp`} kind="otp" label={t(key("otpCode"))}
            minLength={minCode} maxLength={maxCode} value={code} onChange={setCode}
          />
          <ConnectorSubmit
            busy={complete.isPending}
            label={t(key("validate"))} busyLabel={t(key("validating"))}
          />
        </form>
      )}
    </div>
  )
}
