import { getErrorCode, getErrorDetail, getErrorStatus } from '@/lib/errors'
import type { SidecarProviderId } from '@/features/sync/providers'

export const PICSOU_NEW_ISSUE_URL = 'https://github.com/Cloeille/picsou-finance/issues/new'

/**
 * Canonical connector slugs allowed in a broken-connector GitHub issue report.
 * Only static connector identifiers are permitted — never an institution name,
 * account name, IBAN, or user-supplied text.
 */
export const BANK_CONNECTOR_IDS = [
  'enable-banking',
  'amex',
  'amundi',
  'banque-populaire',
  'bnp',
  'bourse-direct',
  'bourso',
  'caisse-epargne',
  'cic',
  'cmes',
  'corum',
  'degiro',
  'fortuneo',
  'lbp',
  'natixis',
  'premiere-brique',
  'revolut',
  'sofidy',
  'trade-republic',
] as const

export type BankConnectorId = (typeof BANK_CONNECTOR_IDS)[number]

const BANK_CONNECTOR_ID_SET: ReadonlySet<string> = new Set(BANK_CONNECTOR_IDS)

/** Maps frontend `sidecarProviders` keys to canonical connector report slugs. */
export const SIDECAR_PROVIDER_TO_CONNECTOR_ID = {
  amex: 'amex',
  amundi: 'amundi',
  banquePopulaire: 'banque-populaire',
  bnp: 'bnp',
  bourseDirect: 'bourse-direct',
  bourso: 'bourso',
  caisseEpargne: 'caisse-epargne',
  cic: 'cic',
  cmes: 'cmes',
  corum: 'corum',
  fortuneo: 'fortuneo',
  lbp: 'lbp',
  natixis: 'natixis',
  premiereBrique: 'premiere-brique',
  sofidy: 'sofidy',
} as const satisfies Record<SidecarProviderId, BankConnectorId>

/**
 * Strict allowlist of typed connector error codes (`SidecarErrorCode` plus the
 * typed Revolut / Enable Banking codes already exposed to the frontend). Any
 * value outside this set is replaced by `UNKNOWN` so free-text bank messages or
 * personal data can never enter the report URL.
 */
export const KNOWN_CONNECTOR_ERROR_CODES: ReadonlySet<string> = new Set([
  'INVALID_CREDENTIALS',
  'INVALID_OTP',
  'MFA_INVALID',
  'AUTH_ATTEMPT_EXPIRED',
  'SESSION_EXPIRED',
  'APP_VALIDATION_TIMEOUT',
  'APP_VALIDATION_CANCELLED',
  'SAFEKEY_TIMEOUT',
  'CAPTCHA_BLOCKED',
  'FRAUD_ACK_REQUIRED',
  'IDENTITY_SELECTION_UNSUPPORTED',
  'MFA_TYPE_UNSUPPORTED',
  'ACTION_REQUIRED',
  'INVESTOR_PROFILE_REQUIRED',
  'FIRST_VISIT_PENDING',
  'EMAIL_UNREACHABLE',
  'ACCOUNT_INACTIVE',
  'RATE_LIMITED',
  'MULTIPLE_CONTRACTS',
  'KEYPAD_CHANGED',
  'KEYPAD_EXPIRED',
  'INVALID_POSITIONS',
  'INVALID_SESSION_STATE',
  'PORTFOLIO_INCOMPLETE',
  'UPSTREAM_FORMAT_CHANGED',
  'UPSTREAM_UNAVAILABLE',
  'INVALID_DATA',
  'INTERNAL_ERROR',
  'HUMAN_VERIFICATION_REQUIRED',
  'ENABLE_BANKING_NOT_CONFIGURED',
  'ENABLE_BANKING_NO_ACCOUNTS',
  'SYNC_FAILED',
  'UNKNOWN',
])

export type ConnectorRuntime = 'desktop' | 'web'

/**
 * Strict allowlist of connector workflow steps allowed in a broken-connector
 * GitHub issue report so maintainers know which phase failed without leaking
 * any user or bank data. A step names the call that failed, not the parser stage:
 * - `initiate`: opening the login (credentials sent, consent or keypad requested)
 * - `keypad`: sending the code typed on the bank's keypad
 * - `webview`: the bank's own sign-in page, in the Picsou Desktop window or the remote view
 * - `complete`: ending the login (second factor, bank callback, account selection)
 * - `sync`: importing the accounts once connected
 * - `status`: reading the connection's state
 * - `disconnect`: removing the connection
 * Leave it out when the failing call is not known: a wrong step is worse than none.
 */
export const CONNECTOR_REPORT_STEPS = [
  'initiate',
  'keypad',
  'webview',
  'complete',
  'sync',
  'status',
  'disconnect',
] as const

export type ConnectorReportStep = (typeof CONNECTOR_REPORT_STEPS)[number]

const CONNECTOR_REPORT_STEP_SET: ReadonlySet<string> = new Set(CONNECTOR_REPORT_STEPS)

/**
 * Subset of `KNOWN_CONNECTOR_ERROR_CODES` that represent an actual connector,
 * parser, upstream, or internal failure worth reporting on GitHub. Expected
 * user/session errors (`SESSION_EXPIRED`, `INVALID_CREDENTIALS`, `RATE_LIMITED`,
 * `HUMAN_VERIFICATION_REQUIRED`, timeouts, bank-side actions) are excluded so
 * routine re-authentication prompts do not generate noise issues.
 */
export const REPORTABLE_CONNECTOR_ERROR_CODES: ReadonlySet<string> = new Set([
  'CAPTCHA_BLOCKED',
  'IDENTITY_SELECTION_UNSUPPORTED',
  'MFA_TYPE_UNSUPPORTED',
  'MULTIPLE_CONTRACTS',
  'KEYPAD_CHANGED',
  'INVALID_POSITIONS',
  'INVALID_SESSION_STATE',
  'PORTFOLIO_INCOMPLETE',
  'UPSTREAM_FORMAT_CHANGED',
  'UPSTREAM_UNAVAILABLE',
  'INVALID_DATA',
  'INTERNAL_ERROR',
  'ENABLE_BANKING_NO_ACCOUNTS',
  'SYNC_FAILED',
  'UNKNOWN',
])

const REPORT_CONTEXT_PROMPT = [
  '## Additional context (optional)',
  '- What happened or which account type / regional bank you were connecting:',
  '',
  'This issue is public: leave out names, balances, account numbers, credentials, links and log files.',
].join('\n')

const SAFE_VERSION_RE = /^v?\d{1,4}\.\d{1,4}\.\d{1,4}(?:-[0-9A-Za-z.-]{1,20})?(?:\+[0-9A-Za-z.-]{1,20})?$/

/** Returns the code if it is in the typed allowlist, otherwise `'UNKNOWN'`. */
export function sanitizeConnectorErrorCode(code?: string | null): string {
  if (typeof code === 'string' && KNOWN_CONNECTOR_ERROR_CODES.has(code)) {
    return code
  }
  return 'UNKNOWN'
}

/** Returns the step if it is in the typed allowlist, otherwise `undefined`. */
export function sanitizeConnectorReportStep(step?: string | null): ConnectorReportStep | undefined {
  if (typeof step === 'string' && CONNECTOR_REPORT_STEP_SET.has(step)) {
    return step as ConnectorReportStep
  }
  return undefined
}

/**
 * Returns `true` when the typed connector error code warrants a broken-connector
 * GitHub issue report, and `false` for expected user or session-lifecycle errors.
 */
export function isReportableConnectorErrorCode(code?: string | null): boolean {
  return REPORTABLE_CONNECTOR_ERROR_CODES.has(sanitizeConnectorErrorCode(code))
}

/**
 * Extracts a typed, allowlisted error code from an Axios/API failure, never
 * returning free-text error messages or bank payloads.
 */
export function extractTypedErrorCode(err: unknown): string {
  const code = getErrorCode(err)
  if (code && KNOWN_CONNECTOR_ERROR_CODES.has(code)) return code
  if (getErrorStatus(err) === 429) return 'RATE_LIMITED'
  const detail = getErrorDetail(err)
  if (detail && KNOWN_CONNECTOR_ERROR_CODES.has(detail)) return detail
  return 'UNKNOWN'
}

function sanitizeAppVersion(version?: string | null): string {
  const trimmed = typeof version === 'string' ? version.trim() : ''
  return SAFE_VERSION_RE.test(trimmed) ? trimmed : 'unknown'
}

export interface ConnectorReportInput {
  connectorId: BankConnectorId
  errorCode?: string | null
  step?: ConnectorReportStep | string | null
  appVersion?: string | null
  runtime: ConnectorRuntime
}

export interface ConnectorReport {
  connectorId: string
  errorCode: string
  step?: ConnectorReportStep
  appVersion: string
  runtime: ConnectorRuntime
  title: string
  body: string
  url: string
}

/**
 * Builds the exact prefilled GitHub issue title, body, and URL for a broken
 * bank connector using ONLY allowlisted technical fields plus a static optional
 * context prompt.
 */
export function buildConnectorReport(input: ConnectorReportInput): ConnectorReport {
  const connectorId = BANK_CONNECTOR_ID_SET.has(input.connectorId) ? input.connectorId : 'unknown'
  const errorCode = sanitizeConnectorErrorCode(input.errorCode)
  const step = sanitizeConnectorReportStep(input.step)
  const appVersion = sanitizeAppVersion(input.appVersion)
  const runtime: ConnectorRuntime = input.runtime === 'desktop' ? 'desktop' : 'web'

  const title = `Broken bank connector: ${connectorId} (${errorCode})`
  const metadataLines = [
    `- Connector: ${connectorId}`,
    `- Error code: ${errorCode}`,
    ...(step ? [`- Step: ${step}`] : []),
    `- App version: ${appVersion}`,
    `- Runtime: ${runtime}`,
  ]
  const body = `${metadataLines.join('\n')}\n\n${REPORT_CONTEXT_PROMPT}`

  const params = new URLSearchParams({ title, body })
  const url = `${PICSOU_NEW_ISSUE_URL}?${params.toString()}`

  return { connectorId, errorCode, ...(step ? { step } : {}), appVersion, runtime, title, body, url }
}
