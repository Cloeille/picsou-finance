import { api } from '@/lib/api-client'
import type { AiCallLogPage, TelemetrySettings } from '@/types/api'

export interface AdminSecuritySettings {
  allowedOrigins: string[]
  secureCookies: boolean
}

/** The user-editable credential fields (the PUT body). The Key ID is derived
 *  server-side from the Application ID (they are the same value in EB). */
export interface AdminEnableBankingCredentials {
  applicationId: string
  redirectUri: string
}

/** Read shape: credentials plus the server-derived key-present flag. */
export interface AdminEnableBankingSettings extends AdminEnableBankingCredentials {
  privateKeyPresent: boolean
}

export interface EnableBankingKeypairResponse {
  publicKeyPem: string
  regenerated: boolean
}

export interface AdminAiSettings {
  provider: string   // 'none' | 'anthropic' | 'openai' | 'gemini' | 'mistral' | 'openrouter' | 'ollama' | 'custom'
  model: string
  baseUrl: string
  apiKeyPresent: boolean
  maxConcurrency: number
}

/** Write body. apiKey omitted/empty = keep the existing stored key. */
export interface AdminAiRequest {
  provider: string
  model: string
  baseUrl: string
  apiKey?: string
  maxConcurrency?: number
}

export interface AdminAiModelsRequest {
  provider: string
  baseUrl: string
  apiKey: string
}

export interface AiTestResult {
  ok: boolean
  message: string
}

export interface AiModelsResult {
  ok: boolean
  message?: string
  models: string[]
}

export interface AdminSyncScheduleSettings {
  times: string[]
  timezone: string
}

/** Read shape only: the stored proxy URL is never sent to the browser, only
 *  whether one is configured and the host it points at. */
export interface AdminBoursoNetworkSettings {
  proxyConfigured: boolean
  proxyHost: string | null
}

export interface AdminSettings {
  security: AdminSecuritySettings
  enableBanking: AdminEnableBankingSettings
  integrations: Record<string, boolean>
  ai: AdminAiSettings
  telemetry: TelemetrySettings
  syncSchedule: AdminSyncScheduleSettings
  boursoNetwork: AdminBoursoNetworkSettings
}

export const adminApi = {
  getSettings: () =>
    api.get<AdminSettings>('/admin/settings').then(r => r.data),

  updateSecurity: (body: AdminSecuritySettings) =>
    api.put<void>('/admin/settings/security', body).then(r => r.data),

  updateSyncSchedule: (times: string[]) =>
    api.put<void>('/admin/settings/sync-schedule', { times }).then(r => r.data),

  /** `null` clears the stored proxy URL. */
  updateBoursoProxy: (proxyUrl: string | null) =>
    api.put<void>('/admin/settings/bourso/proxy', { proxyUrl }).then(r => r.data),

  updateEnableBanking: (body: AdminEnableBankingCredentials) =>
    api.put<void>('/admin/settings/enablebanking', body).then(r => r.data),

  generateEnableBankingKeyPair: () =>
    api.post<EnableBankingKeypairResponse>('/admin/settings/enablebanking/keypair')
      .then(r => r.data),

  importEnableBankingPrivateKey: (privatePem: string) =>
    api.post<EnableBankingKeypairResponse>('/admin/settings/enablebanking/keypair/import', { privatePem })
      .then(r => r.data),

  reloadCorsFromEnv: () =>
    api.post<{ allowedOrigins: string[] }>('/admin/settings/cors/reload-from-env')
      .then(r => r.data),

  updateAi: (body: AdminAiRequest) =>
    api.put<void>('/admin/settings/ai', body).then(r => r.data),

  updateTelemetry: (enabled: boolean) =>
    api.put<void>('/admin/settings/telemetry', { enabled }).then(r => r.data),

  testAi: (body: AdminAiRequest) =>
    api.post<AiTestResult>('/admin/settings/ai/test', body).then(r => r.data),

  listAiModels: (body: AdminAiModelsRequest) =>
    api.post<AiModelsResult>('/admin/settings/ai/models', body).then(r => r.data),

  listAiCalls: (limit: number, offset: number) =>
    api.get<AiCallLogPage>('/admin/ai-calls', { params: { limit, offset } }).then(r => r.data),

  getInstanceStatus: () =>
    api.get<InstanceStatus>('/admin/instance-status', { skipGlobalErrorRedirect: true }).then(r => r.data),

  getEbCallLog: () =>
    api.get<EbCallEntry[]>('/admin/enablebanking/call-log').then(r => r.data),

  clearEbCallLog: () =>
    api.delete<void>('/admin/enablebanking/call-log').then(r => r.data),
}

export type SidecarIssueCode = 'SIDECAR_UNREACHABLE' | 'SIDECAR_OUTDATED'

export interface InstanceStatusIssue {
  code: SidecarIssueCode
  sidecar: string
  expectedBase: string | null
}

export interface InstanceStatusUpdate {
  latestVersion: string
  releaseUrl: string
}

export interface InstanceStatus {
  currentVersion: string
  update: InstanceStatusUpdate | null
  issues: InstanceStatusIssue[]
}

export interface EbCallEntry {
  timestamp: string
  method: string
  url: string
  requestBody: string
  responseStatus: number
  responseBody: string
}
