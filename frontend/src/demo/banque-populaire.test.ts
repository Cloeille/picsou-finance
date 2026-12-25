import { AxiosHeaders } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type {
  Account,
  BanquePopulaireAuthCompleteResponse,
  BanquePopulaireAuthKeypadResponse,
  BanquePopulaireDeleteResponse,
  BanquePopulaireSessionStatus,
  DashboardData,
} from '@/types/api'
import { mockAccounts, mockBanquePopulaireAccounts } from './data/accounts'
import { createDemoAdapter } from './index'

const inactiveSession = {
  id: null,
  identifierHint: null,
  isActive: false,
  syncStatus: 'IDLE',
  lastSyncStartedAt: null,
  lastSyncCompletedAt: null,
  lastSyncError: null,
  unsupported: [],
  unsupportedCount: 0,
} satisfies BanquePopulaireSessionStatus

describe('demo Banque Populaire session contracts', () => {
  const adapter = createDemoAdapter()
  const call = (method: string, url: string) =>
    adapter({ method, url, headers: new AxiosHeaders() }).then((response) => response.data)

  afterEach(() => {
    vi.useRealTimers()
  })

  it.each([
    { method: 'GET', url: '/banque-populaire/status', expected: inactiveSession },
    {
      method: 'POST', url: '/banque-populaire/auth/keypad',
      expected: { processId: 'demo', status: 'SECURPASS_PENDING' } satisfies BanquePopulaireAuthKeypadResponse,
    },
    {
      method: 'POST', url: '/banque-populaire/auth/complete',
      expected: { connected: true } satisfies BanquePopulaireAuthCompleteResponse,
    },
    {
      method: 'DELETE', url: '/banque-populaire/session',
      expected: { removed: true, bankSessionRevoked: false, message: '' } satisfies BanquePopulaireDeleteResponse,
    },
  ])('answers $method $url', async ({ method, url, expected }) => {
    const response = await adapter({ method, url, headers: new AxiosHeaders() })

    expect(response.status).toBe(200)
    expect(response.data).toEqual(expected)
  })

  it('reports SUCCESS only after the first sync, and idle again after disconnect', async () => {
    await call('POST', '/banque-populaire/auth/complete')
    // Live but not synced yet: a status read before the sync never shows SUCCESS.
    expect(await call('GET', '/banque-populaire/status')).toMatchObject({ isActive: true, syncStatus: 'IDLE' })
    const synced = await call('POST', '/banque-populaire/sync')
    expect(synced).toMatchObject({ isActive: true, syncStatus: 'SUCCESS', lastSyncError: null })
    expect(await call('GET', '/banque-populaire/status')).toMatchObject({ isActive: true, syncStatus: 'SUCCESS' })

    await call('DELETE', '/banque-populaire/session')
    expect(await call('GET', '/banque-populaire/status')).toEqual(inactiveSession)
  })

  it('stamps the sync time once, whatever the number of status reads', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-11-05T10:00:00Z'))
    await call('DELETE', '/banque-populaire/session')
    await call('POST', '/banque-populaire/auth/complete')

    const synced = await call('POST', '/banque-populaire/sync')
    vi.setSystemTime(new Date('2026-11-05T10:05:00Z'))
    const firstRead = await call('GET', '/banque-populaire/status')
    vi.setSystemTime(new Date('2026-11-05T10:10:00Z'))
    const secondRead = await call('GET', '/banque-populaire/status')

    expect(synced.lastSyncCompletedAt).toBe('2026-11-05T10:00:00.000Z')
    expect(firstRead).toMatchObject({
      lastSyncStartedAt: '2026-11-05T10:00:00.000Z',
      lastSyncCompletedAt: '2026-11-05T10:00:00.000Z',
    })
    expect(secondRead).toEqual(firstRead)

    const resynced = await call('POST', '/banque-populaire/sync')
    expect(resynced.lastSyncCompletedAt).toBe('2026-11-05T10:10:00.000Z')
    expect(await call('GET', '/banque-populaire/status')).toEqual(resynced)

    await call('DELETE', '/banque-populaire/session')
    expect(await call('GET', '/banque-populaire/status')).toMatchObject({
      lastSyncStartedAt: null,
      lastSyncCompletedAt: null,
    })
  })

  it('answers initiate with a ten-key pad, whatever the region', async () => {
    const response = await adapter({
      method: 'POST',
      url: '/banque-populaire/auth/initiate',
      data: JSON.stringify({ customerId: '123', region: 'BRED' }),
      headers: new AxiosHeaders(),
    })

    expect(response.status).toBe(200)
    expect(response.data.processId).toBe('demo')
    expect(response.data.keypad.images).toHaveLength(10)
    expect(response.data.expiresInSeconds).toBe(90)
  })
})

describe('demo Banque Populaire connections', () => {
  let call: <T = unknown>(method: string, url: string, extra?: { data?: unknown, params?: unknown }) => Promise<T>

  beforeEach(async () => {
    // The adapter waits 200-600 ms per call: the shortest wait keeps a many-call test well inside its timeout.
    vi.spyOn(Math, 'random').mockReturnValue(0)
    vi.resetModules()
    const { createDemoAdapter: freshAdapter } = await import('./index')
    const adapter = freshAdapter()
    call = <T = unknown>(method: string, url: string, extra: { data?: unknown, params?: unknown } = {}) =>
      adapter({
        method,
        url,
        headers: new AxiosHeaders(),
        data: extra.data === undefined ? undefined : JSON.stringify(extra.data),
        params: extra.params,
      }).then((response) => response.data as T)
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  const login = async (customerId: string, region = 'BRED') => {
    await call('POST', '/banque-populaire/auth/initiate', { data: { customerId, region } })
    await call('POST', '/banque-populaire/auth/complete')
  }
  const sessions = () => call<Array<{ id: number, identifierHint: string }>>('GET', '/banque-populaire/sessions')

  it('keeps the first connection when a second login uses another identifier', async () => {
    await login('AA1234')
    await login('BB5678')

    expect(await sessions()).toMatchObject([
      { id: 1, identifierHint: '234' },
      { id: 2, identifierHint: '678' },
    ])
  })

  it('gives an identifier shorter than six characters no hint, as the backend does', async () => {
    await login('A1234')
    await login('AA1234')

    expect(await sessions()).toMatchObject([
      { id: 1, identifierHint: null },
      { id: 2, identifierHint: '234' },
    ])
  })

  it('replaces a connection when the same identifier signs in again, and never reuses an id', async () => {
    await login('AA1234')
    await login('AA1234')

    expect(await sessions()).toMatchObject([{ id: 2, identifierHint: '234' }])
  })

  it('removes only the connection named by sessionId and leaves the others when it is unknown', async () => {
    await login('AA1234')
    await login('BB5678')

    const unknown = await call<{ removed: boolean }>('DELETE', '/banque-populaire/session', { params: { sessionId: 99 } })
    expect(unknown.removed).toBe(false)
    expect(await sessions()).toHaveLength(2)

    const one = await call<{ removed: boolean }>('DELETE', '/banque-populaire/session', { params: { sessionId: 1 } })
    expect(one.removed).toBe(true)
    expect(await sessions()).toMatchObject([{ id: 2 }])
    expect(await call('GET', '/banque-populaire/status')).toMatchObject({ isActive: true })

    await call('DELETE', '/banque-populaire/session')
    expect(await sessions()).toEqual([])
    expect(await call('GET', '/banque-populaire/status')).toMatchObject({ isActive: false })
  }, 20_000)

  it('keeps two connections whose identifiers end the same way', async () => {
    await login('AA123456')
    await login('BB123456')

    expect(await sessions()).toMatchObject([
      { id: 1, identifierHint: '456' },
      { id: 2, identifierHint: '456' },
    ])
  })

  it('keeps one connection per region for the same identifier', async () => {
    await login('AA123456', 'BRED')
    await login('AA123456', 'RIVES_DE_PARIS')

    expect(await sessions()).toHaveLength(2)
  })

  it('replaces the connection of the same identifier in the same region', async () => {
    await login('AA123456', 'BRED')
    await login('BB123456', 'BRED')
    await login('AA123456', 'BRED')

    expect(await sessions()).toMatchObject([{ id: 2 }, { id: 3 }])
  })

  it('never exposes the full identifier', async () => {
    await login('AA123456')

    expect(JSON.stringify(await sessions())).not.toContain('AA123456')
    expect(JSON.stringify(await call('GET', '/banque-populaire/status'))).not.toContain('AA123456')
  })

  it('reports SUCCESS for the aggregate as soon as one connection synced, like the backend', async () => {
    await login('AA1234')
    expect(await call('GET', '/banque-populaire/status')).toMatchObject({ isActive: true, syncStatus: 'IDLE' })

    await call('POST', '/banque-populaire/sync')
    await login('BB5678')

    // One SUCCESS and one IDLE: the backend picks SUCCESS, and IDLE is only the fallback.
    expect(await call('GET', '/banque-populaire/status')).toMatchObject({ isActive: true, syncStatus: 'SUCCESS' })
    await call('POST', '/banque-populaire/sync')
    expect(await call('GET', '/banque-populaire/status')).toMatchObject({ syncStatus: 'SUCCESS' })
  })
})

describe('demo Banque Populaire accounts', () => {
  let call: <T = unknown>(method: string, url: string) => Promise<T>
  const fixtureIds = mockBanquePopulaireAccounts.map((account) => account.id)
  const demoAccounts = () => call<Account[]>('GET', '/accounts')
  const idsOf = (accounts: Account[]) => accounts.map((account) => account.id)

  beforeEach(async () => {
    vi.resetModules()
    const { createDemoAdapter: freshAdapter } = await import('./index')
    const adapter = freshAdapter()
    call = <T = unknown>(method: string, url: string) =>
      adapter({ method, url, headers: new AxiosHeaders() }).then((response) => response.data as T)
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('takes ids no other demo account uses', () => {
    const taken = new Set(mockAccounts.map((account) => account.id))
    expect(fixtureIds.every((id) => !taken.has(id))).toBe(true)
    expect(new Set(fixtureIds).size).toBe(fixtureIds.length)
  })

  it('adds a current account and a Livret A, stamped with the sync time, on the first sync only', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-11-05T10:00:00Z'))
    const before = await demoAccounts()
    expect(before.filter((account) => fixtureIds.includes(account.id))).toEqual([])

    await call('POST', '/banque-populaire/auth/complete')
    await call('POST', '/banque-populaire/sync')
    const after = await demoAccounts()

    expect(before).toHaveLength(mockAccounts.length)
    expect(after).toHaveLength(mockAccounts.length + fixtureIds.length)
    const added = after.filter((account) => fixtureIds.includes(account.id))
    expect(added.map((account) => account.type).sort()).toEqual(['CHECKING', 'LIVRET_A'])
    for (const account of added) {
      expect(account).toMatchObject({
        provider: 'Banque Populaire Rives de Paris',
        isManual: false,
        currency: 'EUR',
        createdAt: '2026-11-05T10:00:00.000Z',
        lastSyncedAt: '2026-11-05T10:00:00.000Z',
      })
      expect(await call('GET', `/accounts/${account.id}`)).toEqual(account)
      expect(await call('GET', `/accounts/${account.id}/transactions`)).toEqual([])
    }

    // A later sync adds nothing, keeps createdAt and restamps lastSyncedAt.
    vi.setSystemTime(new Date('2026-11-05T10:10:00Z'))
    await call('POST', '/banque-populaire/sync')
    const resynced = await demoAccounts()
    expect(idsOf(resynced)).toEqual(idsOf(after))
    for (const account of resynced.filter((a) => fixtureIds.includes(a.id))) {
      expect(account).toMatchObject({
        createdAt: '2026-11-05T10:00:00.000Z',
        lastSyncedAt: '2026-11-05T10:10:00.000Z',
      })
    }
    expect(resynced.filter((a) => !fixtureIds.includes(a.id)))
      .toEqual(after.filter((a) => !fixtureIds.includes(a.id)))
    // Every demo call waits 200-600 ms, and this one makes about ten.
  }, 15_000)

  it('keeps one of each account through a disconnect, a reconnect and a new sync', async () => {
    await call('POST', '/banque-populaire/auth/complete')
    await call('POST', '/banque-populaire/sync')
    await call('POST', '/banque-populaire/sync')
    await call('DELETE', '/banque-populaire/session')
    expect(idsOf(await demoAccounts())).toEqual(expect.arrayContaining(fixtureIds))

    await call('POST', '/banque-populaire/auth/complete')
    await call('POST', '/banque-populaire/sync')

    const ids = idsOf(await demoAccounts())
    for (const id of fixtureIds) expect(ids.filter((accountId) => accountId === id)).toHaveLength(1)
    expect(new Set(ids).size).toBe(ids.length)
  })

  it('counts the new accounts in the dashboard and gives them a balance history', async () => {
    await call('POST', '/banque-populaire/auth/complete')
    await call('POST', '/banque-populaire/sync')

    const dashboard = await call<DashboardData>('GET', '/dashboard')
    expect(dashboard.distribution.map((row) => row.accountId)).toEqual(expect.arrayContaining(fixtureIds))
    for (const account of mockBanquePopulaireAccounts) {
      const history = await call<{ balance: number }[]>('GET', `/accounts/${account.id}/history`)
      expect(history.at(-1)?.balance).toBe(account.currentBalanceEur)
      expect(history.length).toBeGreaterThan(1)
    }
  })
})
