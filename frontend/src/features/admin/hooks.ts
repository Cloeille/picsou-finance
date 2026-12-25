import { keepPreviousData, useQuery, useMutation } from '@tanstack/react-query'
import { ANY_PROFILE } from '@/features/family/profile-switch'
import { useInvalidatingMutation } from '@/hooks/use-invalidating-mutation'
import { adminApi } from './api'
import { telemetryKeys } from '@/features/telemetry/hooks'
import type {
  AdminSecuritySettings,
  AdminEnableBankingCredentials,
  AdminAiRequest,
  AdminAiModelsRequest,
} from './api'

export const adminKeys = {
  all: ['admin'] as const,
  settings: () => [...adminKeys.all, 'settings'] as const,
}

export function useAdminSettings(enabled = true) {
  return useQuery({
    queryKey: adminKeys.settings(),
    queryFn: adminApi.getSettings,
    enabled,
    staleTime: 60_000,
  })
}

export function useUpdateSecurity() {
  return useInvalidatingMutation({
    mutationFn: (body: AdminSecuritySettings) => adminApi.updateSecurity(body),
    invalidates: [adminKeys.settings()],
    awaitRefresh: true,
  })
}

export function useUpdateSyncSchedule() {
  return useInvalidatingMutation({
    mutationFn: (times: string[]) => adminApi.updateSyncSchedule(times),
    invalidates: [adminKeys.settings()],
    awaitRefresh: true,
  })
}

export function useUpdateBoursoProxy() {
  return useInvalidatingMutation({
    mutationFn: (proxyUrl: string | null) => adminApi.updateBoursoProxy(proxyUrl),
    invalidates: [adminKeys.settings()],
    awaitRefresh: true,
  })
}

export function useUpdateEnableBanking() {
  return useInvalidatingMutation({
    mutationFn: (body: AdminEnableBankingCredentials) => adminApi.updateEnableBanking(body),
    invalidates: [adminKeys.settings()],
    awaitRefresh: true,
  })
}

export function useGenerateEnableBankingKeyPair() {
  return useInvalidatingMutation({
    mutationFn: () => adminApi.generateEnableBankingKeyPair(),
    invalidates: [adminKeys.settings()],
    awaitRefresh: true,
  })
}

export function useImportEnableBankingPrivateKey() {
  return useInvalidatingMutation({
    mutationFn: (privatePem: string) => adminApi.importEnableBankingPrivateKey(privatePem),
    invalidates: [adminKeys.settings()],
    awaitRefresh: true,
  })
}

export function useReloadCorsFromEnv() {
  return useInvalidatingMutation({
    mutationFn: () => adminApi.reloadCorsFromEnv(),
    invalidates: [adminKeys.settings()],
    awaitRefresh: true,
  })
}

async function scrubApiKey<T extends { apiKey?: string }, R>(
  body: T,
  fn: (payload: T) => Promise<R>,
): Promise<R> {
  try {
    return await fn({ ...body })
  } finally {
    if (body.apiKey) body.apiKey = ''
  }
}

export function useUpdateAi() {
  return useInvalidatingMutation({
    mutationFn: (body: AdminAiRequest) => scrubApiKey(body, (p) => adminApi.updateAi(p)),
    // Budget settings carry `aiAvailable`, which decides whether "Categorize with AI" is offered.
    invalidates: [adminKeys.settings(), ['budget', 'settings']],
    awaitRefresh: true,
  })
}

/** Consent is instance-wide: refresh both the admin view and the config the SDK reads. */
export function useUpdateTelemetry() {
  return useInvalidatingMutation({
    mutationFn: (enabled: boolean) => adminApi.updateTelemetry(enabled),
    meta: ANY_PROFILE,
    invalidates: [adminKeys.settings(), telemetryKeys.config()],
    awaitRefresh: true,
  })
}

export function useTestAi() {
  return useMutation({
    mutationFn: (body: AdminAiRequest) => scrubApiKey(body, (p) => adminApi.testAi(p)),
  })
}

export function useListAiModels() {
  return useMutation({
    mutationFn: (body: AdminAiModelsRequest) => scrubApiKey(body, (p) => adminApi.listAiModels(p)),
  })
}

/** One page of the categorisation request log, read only while its panel is open. */
export function useAiCalls(limit: number, offset: number, enabled = true) {
  return useQuery({
    queryKey: [...adminKeys.all, 'ai-calls', limit, offset],
    queryFn: () => adminApi.listAiCalls(limit, offset),
    staleTime: 10_000,
    enabled,
    // Turning a page keeps the previous one in place until the next arrives, so the list never blanks.
    placeholderData: keepPreviousData,
  })
}

export function useEbCallLog(enabled: boolean) {
  return useQuery({
    queryKey: [...adminKeys.all, 'eb-call-log'],
    queryFn: adminApi.getEbCallLog,
    enabled,
    staleTime: 0,
  })
}

export function useInstanceStatus(enabled = true) {
  return useQuery({
    queryKey: [...adminKeys.all, 'instance-status'],
    queryFn: adminApi.getInstanceStatus,
    enabled,
    staleTime: 5 * 60 * 1000,
  })
}

export function useClearEbCallLog() {
  return useInvalidatingMutation({
    mutationFn: adminApi.clearEbCallLog,
    invalidates: [[...adminKeys.all, 'eb-call-log']],
    awaitRefresh: true,
  })
}
