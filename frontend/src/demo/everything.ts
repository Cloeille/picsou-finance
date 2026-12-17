import { APP_VERSION } from '@/lib/app-version'

/**
 * "Everything on": with `VITE_DEMO_EVERYTHING=true` on top of `VITE_DEMO_MODE=true`, the demo
 * answers as an instance whose administrator turned on every option and where a few things went
 * wrong: single sign-on and two-factor authentication on, AI categorisation and Enable Banking
 * configured, telemetry offered and not yet answered, an update out, two bank services in trouble,
 * one bank connection and one exchange failing. A review then sees each screen in its fullest
 * state, alerts included.
 *
 * The published demo and the browser suite run without it: an alert on every page would read as
 * a broken demo, and the specs expect the quiet instance. Every value is made up.
 */
export const DEMO_EVERYTHING = import.meta.env.VITE_DEMO_EVERYTHING === 'true'

/** The patch after `version`, so the update offered is always the next one, whatever runs. */
function nextPatch(version: string): string {
  const [major, minor, patch] = version.split('.').map(Number)
  return [major, minor, patch].every(Number.isFinite) ? `${major}.${minor}.${patch + 1}` : version
}

const daysAgo = (days: number) => new Date(Date.now() - days * 86_400_000).toISOString()

export const everything = {
  sso: { enabled: true, providerName: 'Authentik' },
  ssoIdentities: [
    {
      id: 1,
      email: 'demo@example.com',
      displayName: 'Demo',
      createdAt: daysAgo(90),
      lastLoginAt: daysAgo(1),
      currentIssuer: true,
    },
  ],
  mfa: { enabled: true, enrolledAt: daysAgo(60), remainingRecoveryCodes: 8 },
  ai: { provider: 'openai', model: 'gpt-4o-mini', baseUrl: '', apiKeyPresent: true, maxConcurrency: 4 },
  enableBanking: {
    applicationId: '00000000-0000-4000-8000-00000000demo',
    redirectUri: 'http://localhost:5173/sync/callback',
    privateKeyPresent: true,
  },
  // Unanswered, so the consent dialog opens on the first page.
  telemetry: { available: true, consent: 'UNSET' as 'ENABLED' | 'DISABLED' | 'UNSET' },
  instanceStatus: {
    currentVersion: APP_VERSION,
    update: { latestVersion: nextPatch(APP_VERSION), releaseUrl: 'https://github.com/Cloeille/picsou-finance/releases' },
    issues: [
      { code: 'SIDECAR_UNREACHABLE', sidecar: 'bnp-auth', expectedBase: null },
      { code: 'SIDECAR_OUTDATED', sidecar: 'lbp-auth', expectedBase: 'sidecar-chromium' },
    ],
  },
  /** Fixed in the sync dialog: it puts a red line at the top of the home's "To do". */
  failedRequisition: {
    id: 2,
    requisitionId: 'demo-requisition-2',
    institutionId: 'SOCIETE_GENERALE',
    institutionName: 'Société Générale',
    status: 'FAILED',
    errorCode: 'EXPIRED',
    authLink: null,
    lastSyncedAt: daysAgo(12),
  },
  /** The second demo exchange, no longer connected. */
  failingExchangeId: 2,
}
