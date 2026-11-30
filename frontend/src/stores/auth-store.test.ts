import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

function memoryStorage(): Storage {
  const m = new Map<string, string>()
  return {
    getItem: k => m.get(k) ?? null, setItem: (k, v) => void m.set(k, String(v)),
    removeItem: k => void m.delete(k), clear: () => m.clear(),
    key: i => [...m.keys()][i] ?? null, get length() { return m.size },
  } as Storage
}

describe('auth-store sessionStorage bootstrap', () => {
  beforeEach(() => { vi.resetModules(); vi.stubGlobal('sessionStorage', memoryStorage()) })
  afterEach(() => { vi.unstubAllGlobals() })

  it.each(['{not-json', 'null', '{}', '42'])('recovers from invalid sessionStorage payload %s', async (raw) => {
    sessionStorage.setItem('picsou_user', raw)
    const { useAuthStore } = await import('./auth-store')
    expect(useAuthStore.getState()).toMatchObject({ user: null, isAuthenticated: false })
    expect(sessionStorage.getItem('picsou_user')).toBeNull()
  })

  it('hydrates a valid stored user and marks isAuthenticated true', async () => {
    const user = { username: 'jane', role: 'MEMBER', memberId: 7, displayName: 'Jane Doe' }
    sessionStorage.setItem('picsou_user', JSON.stringify(user))
    const { useAuthStore } = await import('./auth-store')
    expect(useAuthStore.getState()).toMatchObject({ user, isAuthenticated: true })
  })
})

describe('profile-store setViewMode', () => {
  beforeEach(() => { vi.resetModules(); vi.stubGlobal('localStorage', memoryStorage()) })
  afterEach(() => { vi.unstubAllGlobals() })

  it('preserves activeMemberId for non-family modes and clears it for family mode', async () => {
    const { useProfileStore } = await import('./profile-store')
    useProfileStore.getState().setActiveMember(42)
    useProfileStore.getState().setViewMode('own')
    expect(useProfileStore.getState()).toMatchObject({ activeMemberId: 42, viewMode: 'own' })
    useProfileStore.getState().setViewMode('family')
    expect(useProfileStore.getState()).toMatchObject({ activeMemberId: null, viewMode: 'family' })
  })
})
