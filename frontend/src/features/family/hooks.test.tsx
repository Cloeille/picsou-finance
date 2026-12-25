import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook } from '@testing-library/react'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

function memoryStorage(): Storage {
  const m = new Map<string, string>()
  return {
    getItem: (k) => m.get(k) ?? null,
    setItem: (k, v) => void m.set(k, String(v)),
    removeItem: (k) => void m.delete(k),
    clear: () => m.clear(),
    key: (i) => [...m.keys()][i] ?? null,
    get length() { return m.size },
  } as Storage
}
vi.stubGlobal('localStorage', memoryStorage())

const { deleteMember } = vi.hoisted(() => ({ deleteMember: vi.fn() }))

vi.mock('./api', () => ({
  familyApi: {
    deleteMember,
  },
}))

const { useDeleteMember } = await import('./hooks')
const { useProfileStore } = await import('@/stores/profile-store')

describe('useDeleteMember', () => {
  beforeEach(() => {
    deleteMember.mockReset().mockResolvedValue(undefined)
    useProfileStore.getState().reset()
  })

  it('resets activeMemberId and drops the figures when deleting the active impersonated member', async () => {
    const queryClient = new QueryClient()
    queryClient.setQueryData(['accounts'], [{ name: 'Account of member 9' }])
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    )

    useProfileStore.getState().setActiveMember(9)
    const { result } = renderHook(() => useDeleteMember(), { wrapper })
    await result.current.mutateAsync(9)

    expect(useProfileStore.getState().activeMemberId).toBeNull()
    expect(queryClient.getQueryData(['accounts'])).toBeUndefined()
  })

  it('preserves activeMemberId when deleting a different member', async () => {
    const queryClient = new QueryClient()
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    )

    useProfileStore.getState().setActiveMember(9)
    const { result } = renderHook(() => useDeleteMember(), { wrapper })
    await result.current.mutateAsync(10)

    expect(useProfileStore.getState().activeMemberId).toBe(9)
  })
})
