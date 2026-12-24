import { AxiosHeaders } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { selectQuietDemo } from '@/stores/app-store'

// The everything-on demo answers as an instance with every option on and a few things failing,
// so a review sees each screen in its fullest state. The published demo must stay quiet.

type Call = <T>(method: string, url: string, data?: unknown) => Promise<T>

async function demo(everythingOn: boolean): Promise<Call> {
  vi.resetModules()
  vi.stubEnv('VITE_DEMO_EVERYTHING', everythingOn ? 'true' : '')
  const { createDemoAdapter } = await import('./index')
  const adapter = createDemoAdapter()
  return <T,>(method: string, url: string, data?: unknown) =>
    adapter({
      method,
      url,
      headers: new AxiosHeaders(),
      data: data === undefined ? undefined : JSON.stringify(data),
    }).then((response) => response.data as T)
}

type Requisition = { id: number; status: string }

beforeEach(() => localStorage.clear())
afterEach(() => vi.unstubAllEnvs())

describe('the published demo', () => {
  it('reports no alert, no failure and nothing configured', async () => {
    const call = await demo(false)
    expect(await call('GET', '/admin/instance-status')).toMatchObject({ update: null, issues: [] })
    expect((await call<Requisition[]>('GET', '/sync/status')).map((r) => r.status)).toEqual(['LINKED'])
    expect(await call('GET', '/auth/sign-in-methods')).toMatchObject({ ssoEnabled: false, identities: [] })
    expect(await call('GET', '/admin/settings')).toMatchObject({
      ai: { provider: 'none' },
      enableBanking: { privateKeyPresent: false },
      telemetry: { available: false },
    })
  })
})

describe('the everything-on demo', () => {
  it('turns every option on', async () => {
    const call = await demo(true)
    expect(await call('GET', '/admin/settings')).toMatchObject({
      ai: { provider: 'openai', apiKeyPresent: true },
      enableBanking: { privateKeyPresent: true },
      telemetry: { available: true, consent: 'UNSET' },
    })
    expect(await call('GET', '/auth/mfa/status')).toMatchObject({ enabled: true })
    const methods = await call<{ ssoEnabled: boolean; identities: unknown[] }>('GET', '/auth/sign-in-methods')
    expect(methods.ssoEnabled).toBe(true)
    expect(methods.identities).toHaveLength(1)
  })

  it('raises an update, two bank-service issues and a failed connection', async () => {
    const call = await demo(true)
    const status = await call<{ update: unknown; issues: { code: string }[] }>('GET', '/admin/instance-status')
    expect(status.update).not.toBeNull()
    expect(status.issues.map((i) => i.code)).toEqual(['SIDECAR_UNREACHABLE', 'SIDECAR_OUTDATED'])
    const failed = (await call<Requisition[]>('GET', '/sync/status')).find((r) => r.status === 'FAILED')
    expect(failed).toBeDefined()
  })

  it('fails the failed connection again on retry and drops it once deleted', async () => {
    const call = await demo(true)
    const failed = (await call<Requisition[]>('GET', '/sync/status')).find((r) => r.status === 'FAILED')!
    await expect(call('POST', `/sync/${failed.id}/retry`)).rejects.toMatchObject({ response: { status: 409 } })
    await call('DELETE', `/sync/${failed.id}`)
    expect((await call<Requisition[]>('GET', '/sync/status')).some((r) => r.id === failed.id)).toBe(false)
  })

  it('keeps the telemetry answer across a reload, so the consent dialog asks once', async () => {
    const first = await demo(true)
    await first('PUT', '/admin/settings/telemetry', { enabled: false })
    const reloaded = await demo(true)
    expect(await reloaded('GET', '/telemetry/config')).toMatchObject({ consent: 'DISABLED', dsn: null })
  })

  it('unlinks the provider account and removes the password from the sign-in methods', async () => {
    const call = await demo(true)
    const { identities } = await call<{ identities: { id: number }[] }>('GET', '/auth/sign-in-methods')
    await call('DELETE', `/auth/identities/${identities[0].id}`)
    await call('DELETE', '/auth/password')
    expect(await call('GET', '/auth/sign-in-methods')).toMatchObject({ hasPassword: false, identities: [] })
  })
})

describe('selectQuietDemo', () => {
  it('is quiet only for the published demo', () => {
    expect(selectQuietDemo({ demoMode: true, demoEverything: false })).toBe(true)
    expect(selectQuietDemo({ demoMode: true, demoEverything: true })).toBe(false)
    expect(selectQuietDemo({ demoMode: false, demoEverything: false })).toBe(false)
  })
})
