import { afterEach, describe, expect, it, vi } from 'vitest'
import { AxiosHeaders } from 'axios'
import { createDemoAdapter } from './index'
import type { PremiereBriqueSessionStatus } from '@/types/api'

const disconnected: PremiereBriqueSessionStatus = {
  isActive: false,
  syncStatus: 'IDLE',
  lastSyncStartedAt: null,
  lastSyncCompletedAt: null,
  lastSyncError: null,
}

function call(method: string, url: string) {
  return createDemoAdapter()({ method, url, headers: new AxiosHeaders() }).then(r => r.data)
}

describe('La Première Brique demo connector', () => {
  afterEach(async () => {
    vi.restoreAllMocks()
    await call('DELETE', '/premiere-brique/session')
  })

  // Sync all lists the connector whenever its status is not IDLE.
  it('reports no session', async () => {
    expect(await call('GET', '/premiere-brique/status')).toEqual(disconnected)
  })

  it('signs in in one call, then keeps an active session until it is deleted', async () => {
    expect(await call('POST', '/premiere-brique/sync')).toEqual(disconnected)
    const done = await call('POST', '/premiere-brique/auth')
    expect(done).toMatchObject({ isActive: true, syncStatus: 'SUCCESS', lastSyncError: null })
    expect(done.lastSyncCompletedAt).toEqual(expect.any(String))
    expect(await call('POST', '/premiere-brique/sync')).toMatchObject({ isActive: true, syncStatus: 'SUCCESS' })

    await call('DELETE', '/premiere-brique/session')
    expect(await call('GET', '/premiere-brique/status')).toEqual(disconnected)
  })

  it('registers every endpoint the La Première Brique API calls', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await call('GET', '/premiere-brique/status')
    await call('POST', '/premiere-brique/auth')
    await call('POST', '/premiere-brique/sync')
    await call('DELETE', '/premiere-brique/session')
    expect(warn).not.toHaveBeenCalled()
  })
})
