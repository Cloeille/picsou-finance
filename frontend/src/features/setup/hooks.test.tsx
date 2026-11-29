import { describe, expect, it, vi, beforeEach } from 'vitest'
import { renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { useAppStore } from '@/stores/app-store'
import { setupApi, type SetupStatus } from './api'
import { useSetupStatus } from './hooks'

vi.mock('./api', () => ({ setupApi: { getStatus: vi.fn() } }))

const status = (extra: Partial<SetupStatus>): SetupStatus => ({
  state: 'COMPLETE', needsSetup: false, integrations: {}, ...extra,
})

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

describe('useSetupStatus', () => {
  beforeEach(() => useAppStore.getState().setReferenceCurrency('EUR'))

  it('stores the reference currency the backend reports', async () => {
    vi.mocked(setupApi.getStatus).mockResolvedValue(status({ referenceCurrency: 'CHF' }))
    const { result } = renderHook(() => useSetupStatus(), { wrapper })
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(useAppStore.getState().referenceCurrency).toBe('CHF')
  })

  it('keeps EUR against a backend that does not report one', async () => {
    vi.mocked(setupApi.getStatus).mockResolvedValue(status({}))
    const { result } = renderHook(() => useSetupStatus(), { wrapper })
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(useAppStore.getState().referenceCurrency).toBe('EUR')
  })
})
