import { isAxiosError } from 'axios'
import { useCallback } from 'react'
import { useTranslation } from 'react-i18next'
import { extractTypedErrorCode, sanitizeConnectorErrorCode } from '@/lib/connector-report'
import { getErrorStatus } from '@/lib/errors'
import type { SidecarSessionStatus } from '@/types/api'
import { useConnectorError } from './use-connector-error'

/**
 * The completion request got no answer from the backend: iOS drops it while
 * Safari sits in the background, which is exactly when the user is approving
 * the push in the bank's app. The backend carries on regardless. A proxy that gives up first
 * answers 502 or 504, or 524 for Cloudflare.
 */
export function isLostRequest(value: unknown) {
  const httpStatus = getErrorStatus(value)
  return httpStatus === undefined || [502, 504, 524].includes(httpStatus)
}

/** Whole seconds of a `Retry-After` header, from a plain object or AxiosHeaders. */
function retryAfterSeconds(error: unknown): number | null {
  const headers = (error as { response?: { headers?: unknown } })?.response?.headers as
    | { get?: (name: string) => unknown; [key: string]: unknown }
    | undefined
  if (!headers) return null
  const raw =
    typeof headers.get === 'function'
      ? headers.get('retry-after')
      : (headers['retry-after'] ?? headers['Retry-After'])
  const seconds = Number(raw)
  return Number.isFinite(seconds) && seconds > 0 ? seconds : null
}

export function formatCountdown(totalSeconds: number): string {
  const safe = Math.max(0, totalSeconds)
  const minutes = Math.floor(safe / 60)
  const seconds = safe % 60
  return `${minutes}:${String(seconds).padStart(2, '0')}`
}

// Resolve only known codes. Never use bank text as a translation key or a fallback.
const ERROR_MESSAGE_SUFFIXES: Record<string, string> = {
  KEYPAD_CHANGED: 'keypadChanged',
  KEYPAD_EXPIRED: 'keypadExpired',
  INVALID_POSITIONS: 'invalidPositions',
  INVALID_SESSION_STATE: 'invalidSessionState',
  INVESTOR_PROFILE_REQUIRED: 'investorProfileRequired',
  FRAUD_ACK_REQUIRED: 'fraudAckRequired',
  IDENTITY_SELECTION_UNSUPPORTED: 'identitySelectionUnsupported',
  INVALID_CREDENTIALS: 'invalidCredentials',
  CAPTCHA_BLOCKED: 'captchaBlocked',
  INVALID_OTP: 'invalidCode',
  /** Sofidy names it MFA_INVALID: its code is a wrong or expired e-mail code. */
  MFA_INVALID: 'invalidCode',
  /** Sofidy parks the login until the holder finishes their first visit. */
  FIRST_VISIT_PENDING: 'firstVisitPending',
  /** No e-mail on the account, so no code can be sent to it. */
  EMAIL_UNREACHABLE: 'emailUnreachable',
  ACCOUNT_INACTIVE: 'accountInactive',
  /** Sofidy arms a brute-force counter of its own; the fix is to wait. */
  RATE_LIMITED: 'tooManyAttempts',
  APP_VALIDATION_TIMEOUT: 'appValidationTimeout',
  /** The confirmation was refused in the bank's app (Crédit Mutuel Épargne Salariale). */
  APP_VALIDATION_CANCELLED: 'appValidationCancelled',
  /** The site parks the login on a step only the holder can complete on its website. */
  ACTION_REQUIRED: 'actionRequired',
  /** The site asked for a second factor the connector does not drive (Digipass, Safetrans). */
  MFA_TYPE_UNSUPPORTED: 'mfaTypeUnsupported',
  SAFEKEY_TIMEOUT: 'appValidationTimeout',
  AUTH_ATTEMPT_EXPIRED: 'authAttemptExpired',
  SESSION_EXPIRED: 'sessionExpired',
  /** Only reachable by a provider whose login can see more than one contract. */
  MULTIPLE_CONTRACTS: 'multipleContracts',
  PORTFOLIO_INCOMPLETE: 'portfolioIncomplete',
  UPSTREAM_FORMAT_CHANGED: 'formatChanged',
  INVALID_DATA: 'invalidData',
  UPSTREAM_UNAVAILABLE: 'serverError',
}

interface Translate {
  (key: string): string
  (key: string, options: { minutes: number }): string
}

// A sign-in, status check or disconnect can fail before any import exists.
type Operation = 'request' | 'sync'

export function sidecarErrorMessage(t: Translate, prefix: string, operation: Operation, code?: string | null) {
  const safe = sanitizeConnectorErrorCode(code)
  if (safe === 'INTERNAL_ERROR') return t(operation === 'sync' ? 'sync.failure.internal' : 'common.errors.serverError')
  if (safe === 'MFA_TYPE_UNSUPPORTED' && prefix === 'sync.bnp') return t('sync.bnp.errors.mfaUnsupported')
  if (safe === 'RATE_LIMITED' && hasRetryDelay(prefix)) return t(`${prefix}.errors.rateLimited`)
  const suffix = ERROR_MESSAGE_SUFFIXES[safe]
  return suffix ? t(`${prefix}.errors.${suffix}`) : null
}

function hasRetryDelay(prefix: string) {
  return ['sync.bnp', 'sync.lbp', 'sync.banquePopulaire', 'sync.caisseEpargne'].includes(prefix)
}

export function formatSidecarError(t: Translate, prefix: string, error: unknown, operation: Operation = 'request') {
  if (isAxiosError(error) && !error.response &&
      (error.code === 'ERR_NETWORK' || error.code === 'ECONNABORTED' || error.code === 'ETIMEDOUT')) {
    return t('common.errors.network')
  }
  const status = getErrorStatus(error)
  const code = status === 429 ? 'RATE_LIMITED' : extractTypedErrorCode(error)
  if (code === 'RATE_LIMITED' && hasRetryDelay(prefix)) {
    // BNP and LBP throttle imports separately. Asking the member to sign in again won't help.
    const action = operation === 'sync' && (prefix === 'sync.bnp' || prefix === 'sync.lbp') ? 'tooManySyncs' : 'rateLimited'
    const seconds = retryAfterSeconds(error)
    return seconds
      ? t(`${prefix}.errors.${action}RetryAfter`, { minutes: Math.ceil(seconds / 60) })
      : t(`${prefix}.errors.${action}`)
  }
  // Groupama's provider message explicitly says its portal was unreachable.
  // Reserve it for a typed upstream failure on 5xx responses.
  const fallback = prefix === 'sync.groupamaEs' && status != null && status >= 500 && status < 600
    ? 'common.errors.serverError'
    : `${prefix}.errors.serverError`
  return sidecarErrorMessage(t, prefix, operation, code) ?? t(fallback)
}

// A sync failure alone does not mean the session needs replacing.
export function failureKey(code: string, reconnect: boolean) {
  switch (code) {
    case 'RATE_LIMITED': return 'rateLimited'
    case 'INVALID_CREDENTIALS': return 'credentials'
    case 'FIRST_VISIT_PENDING':
    case 'INVESTOR_PROFILE_REQUIRED':
    case 'ACTION_REQUIRED':
    case 'FRAUD_ACK_REQUIRED': return 'actionRequired'
    case 'SESSION_EXPIRED':
    case 'INVALID_SESSION_STATE': return 'reconnect'
  }
  if (reconnect) return 'reconnect'
  switch (code) {
    case 'UPSTREAM_UNAVAILABLE': return 'unavailable'
    case 'PORTFOLIO_INCOMPLETE': return 'incomplete'
    case 'UPSTREAM_FORMAT_CHANGED': return 'formatChanged'
    case 'INVALID_DATA': return 'invalidData'
    case 'INTERNAL_ERROR': return 'internal'
    default: return 'unknown'
  }
}

type StatusQuery = { data?: SidecarSessionStatus; isError: boolean; error: unknown }

export function useSidecarErrors(prefix: string, status: StatusQuery) {
  const { t: translate, i18n } = useTranslation()
  // The allowlist spans all banks. Even a known code might not have a
  // translation for this provider, for example after a server upgrade.
  const t = useCallback((key: string, options?: { minutes: number }) => {
    if (i18n && !i18n.exists(key)) return translate(`${prefix}.errors.serverError`)
    return options ? translate(key, options) : translate(key)
  }, [i18n, prefix, translate])
  const state = useConnectorError()
  const formatError = useCallback((value: unknown) => formatSidecarError(t, prefix, value), [prefix, t])
  const formatSyncError = useCallback((value: unknown) => formatSidecarError(t, prefix, value, 'sync'), [prefix, t])
  const messageForCode = useCallback((code?: string | null, operation: Operation = 'request') =>
    sidecarErrorMessage(t, prefix, operation, code) ?? t(`${prefix}.errors.serverError`), [prefix, t])

  // Keep the text, code and report action on the same failure. A local validation
  // error takes precedence over a stale job and must never offer a public report.
  const failed = status.data?.syncStatus === 'FAILED'
  const statusError = status.isError ? formatError(status.error) : null
  const visibleError = state.error ?? (failed ? messageForCode(status.data?.lastSyncError, 'sync') : statusError)
  const visibleErrorCode = state.error ? state.errorCode
    : failed ? status.data?.lastSyncError
      : statusError ? extractTypedErrorCode(status.error) : null
  return {
    ...state, messageForCode, formatError, formatSyncError, statusError, visibleError, visibleErrorCode,
    canReportError: state.error ? state.reportable : Boolean(visibleError),
  }
}
