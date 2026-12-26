import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { act, renderHook, waitFor } from "@testing-library/react"
import type { ReactNode } from "react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import type { BourseDirectSessionStatus } from "@/types/api"

const bourseDirectApi = vi.hoisted(() => ({
  getStatus: vi.fn(),
  initiateAuth: vi.fn(),
  completeAuth: vi.fn(),
  sync: vi.fn(),
  clearSession: vi.fn(),
}))

const cryptoExchangeApi = vi.hoisted(() => ({
  add: vi.fn(),
}))

const { trApi, amundiApi, corumApi, sofidyApi, boursoApi, caisseEpargneApi, banquePopulaireApi, fortuneoApi } = vi.hoisted(() => ({
  trApi: { getSessionStatus: vi.fn() },
  amundiApi: { getStatus: vi.fn() },
  corumApi: { getStatus: vi.fn() },
  sofidyApi: { getStatus: vi.fn() },
  boursoApi: { getStatus: vi.fn() },
  caisseEpargneApi: { getStatus: vi.fn() },
  banquePopulaireApi: { getStatus: vi.fn() },
  fortuneoApi: { getStatus: vi.fn() },
}))

vi.mock("./api", () => ({
  bankSyncApi: {},
  trApi,
  cryptoExchangeApi,
  cryptoWalletApi: {},
  finaryApi: {},
  boursoApi,
  caisseEpargneApi,
  banquePopulaireApi,
  bourseDirectApi,
  amundiApi,
  cmesApi: {},
  natixisApi: {},
  cicApi: {},
  amexApi: {},
  fortuneoApi,
  corumApi,
  sofidyApi,
}))

import { syncKeys } from "./keys"

const {
  useTrSessionStatus,
  useProviderStatus,
  useProviderInitiate,
  useProviderComplete,
  useProviderSync,
  useProviderClear,
  useAddCryptoExchange,
  useBpceSessions,
} = await import("./hooks")

const idleStatus: BourseDirectSessionStatus = {
  isActive: false,
  expiresAt: null,
  syncStatus: "IDLE",
  lastSyncStartedAt: null,
  lastSyncCompletedAt: null,
  lastSyncError: null,
}

const queuedStatus: BourseDirectSessionStatus = {
  ...idleStatus,
  isActive: true,
  syncStatus: "QUEUED",
}

function createHarness() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { retry: false },
      mutations: { retry: false },
    },
  })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  return { client, wrapper }
}

describe("Bourse Direct hooks", () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it("loads status through the dedicated query key", async () => {
    bourseDirectApi.getStatus.mockResolvedValue(idleStatus)
    const { client, wrapper } = createHarness()

    const { result } = renderHook(() => useProviderStatus("bourseDirect"), { wrapper })

    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(bourseDirectApi.getStatus).toHaveBeenCalledOnce()
    expect(client.getQueryData(syncKeys.bourseDirect())).toEqual(idleStatus)
  })

  it("forwards credentials to authentication initiation", async () => {
    bourseDirectApi.initiateAuth.mockResolvedValue({
      processId: "process-123",
      mfaRequired: true,
      mfaType: "OTP",
    })
    const { wrapper } = createHarness()
    const { result } = renderHook(() => useProviderInitiate("bourseDirect"), {
      wrapper,
    })

    await act(() =>
      result.current.mutateAsync({ login: "client-42", password: "secret" })
    )

    expect(bourseDirectApi.initiateAuth).toHaveBeenCalledWith(
      "client-42",
      "secret"
    )
  })

  it("stores the queued status returned after OTP completion", async () => {
    bourseDirectApi.completeAuth.mockResolvedValue(queuedStatus)
    const { client, wrapper } = createHarness()
    const { result } = renderHook(() => useProviderComplete("bourseDirect"), {
      wrapper,
    })

    await act(() =>
      result.current.mutateAsync({ processId: "process-123", code: "123456" })
    )

    expect(bourseDirectApi.completeAuth).toHaveBeenCalledWith(
      "process-123",
      "123456"
    )
    expect(client.getQueryData(syncKeys.bourseDirect())).toEqual(queuedStatus)
  })

  it("stores the status returned by a manual synchronization", async () => {
    bourseDirectApi.sync.mockResolvedValue(queuedStatus)
    const { client, wrapper } = createHarness()
    const { result } = renderHook(() => useProviderSync("bourseDirect"), { wrapper })

    await act(() => result.current.mutateAsync())

    expect(bourseDirectApi.sync).toHaveBeenCalledOnce()
    expect(client.getQueryData(syncKeys.bourseDirect())).toEqual(queuedStatus)
  })

  it("invalidates broker status and account views after clearing a session", async () => {
    bourseDirectApi.clearSession.mockResolvedValue(undefined)
    const { client, wrapper } = createHarness()
    const invalidations = vi.spyOn(client, "invalidateQueries")
    const { result } = renderHook(() => useProviderClear("bourseDirect"), {
      wrapper,
    })

    await act(() => result.current.mutateAsync())

    expect(invalidations).toHaveBeenCalledWith({
      queryKey: syncKeys.bourseDirect(),
    })
    expect(invalidations).toHaveBeenCalledWith({ queryKey: ["accounts"] })
    expect(invalidations).toHaveBeenCalledWith({ queryKey: ["dashboard"] })
  })
})

describe("Crypto exchange hooks", () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it("forwards an absent API secret unchanged for single-key exchanges", async () => {
    // Meria takes an API key alone. Forward the request without optional credentials.
    cryptoExchangeApi.add.mockResolvedValue({})
    const { wrapper } = createHarness()
    const { result } = renderHook(() => useAddCryptoExchange(), { wrapper })

    await act(() =>
      result.current.mutateAsync({ type: "MERIA", apiKey: "meria-key" }),
    )

    expect(cryptoExchangeApi.add).toHaveBeenCalledWith({ type: "MERIA", apiKey: "meria-key" }, expect.anything())
  })
})

describe("completed sidecar syncs", () => {
  it.each([
    { name: "Bourse Direct", api: bourseDirectApi, id: "bourseDirect" as const },
    { name: "Amundi", api: amundiApi, id: "amundi" as const },
    { name: "CORUM", api: corumApi, id: "corum" as const },
    { name: "Sofidy", api: sofidyApi, id: "sofidy" as const },
  ])("refreshes all balance-derived views when $name finishes", async ({ api, id }) => {
    api.getStatus.mockResolvedValue({ ...queuedStatus, syncStatus: "RUNNING" })
    const { client, wrapper } = createHarness()
    const keys = [
      ["accounts"], ["accounts", 42], ["dashboard"],
      ["real-estate", "summary"], ["analysis", "wealth-pyramid"],
    ]
    keys.forEach(key => client.setQueryData(key, { previous: true }))
    const { result } = renderHook(() => {
      const status = useProviderStatus(id)
      return { isSuccess: status.isSuccess, refetch: status.refetch }
    }, { wrapper })
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    keys.forEach(key => expect(client.getQueryState(key)?.isInvalidated).toBe(false))

    api.getStatus.mockResolvedValue({
      ...queuedStatus, syncStatus: "SUCCESS", lastSyncCompletedAt: "2026-10-01T12:00:00Z",
    })
    await act(async () => { await result.current.refetch() })
    await waitFor(() => {
      for (const key of keys) {
        expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
      }
    })
  })
})

describe("completed bank-session syncs", () => {
  it.each([
    { name: "BoursoBank", api: boursoApi, id: "bourso" as const },
    { name: "Caisse d'Epargne", api: caisseEpargneApi, id: "caisseEpargne" as const },
    { name: "Banque Populaire", api: banquePopulaireApi, id: "banquePopulaire" as const },
    { name: "Fortuneo", api: fortuneoApi, id: "fortuneo" as const },
  ])("refreshes accounts and dashboard only when $name finishes", async ({ api, id }) => {
    api.getStatus.mockResolvedValue({ ...queuedStatus, syncStatus: "RUNNING" })
    const { client, wrapper } = createHarness()
    const refreshed = [["accounts"], ["dashboard"]]
    const untouched = [["real-estate", "summary"], ["analysis", "wealth-pyramid"], ["scpi-funds"]]
    ;[...refreshed, ...untouched].forEach(key => client.setQueryData(key, { previous: true }))
    const { result } = renderHook(() => {
      const status = useProviderStatus(id)
      return { isSuccess: status.isSuccess, refetch: status.refetch }
    }, { wrapper })
    await waitFor(() => expect(result.current.isSuccess).toBe(true))

    api.getStatus.mockResolvedValue({
      ...queuedStatus, syncStatus: "SUCCESS", lastSyncCompletedAt: "2026-10-01T12:00:00Z",
    })
    await act(async () => { await result.current.refetch() })
    await waitFor(() => {
      for (const key of refreshed) expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
    })
    for (const key of untouched) expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(false)
  })
})

describe("status hooks do not invalidate on mount for an already-completed sync", () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it.each([
    {
      name: "useProviderStatus",
      mockStatus: (status: Record<string, unknown>) => bourseDirectApi.getStatus.mockResolvedValue(status),
      useHook: () => useProviderStatus("bourseDirect"),
      keys: [["accounts"], ["dashboard"], ["real-estate", "summary"], ["analysis", "wealth-pyramid"]],
    },
    {
      name: "useTrSessionStatus",
      mockStatus: (status: Record<string, unknown>) =>
        trApi.getSessionStatus.mockResolvedValue({ ...status, maskedPhone: "+33 * ** ** ** 78" }),
      useHook: () => useTrSessionStatus(),
      keys: [["accounts"], ["dashboard"]],
    },
  ])("$name skips invalidation on initial SUCCESS and invalidates on a newer completion", async ({ mockStatus, useHook, keys }) => {
    mockStatus({ ...queuedStatus, syncStatus: "SUCCESS", lastSyncCompletedAt: "2026-10-01T12:00:00Z" })
    const { client, wrapper } = createHarness()
    keys.forEach(key => client.setQueryData(key, { cached: true }))

    const { result } = renderHook(() => useHook(), { wrapper })
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    for (const key of keys) expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(false)

    mockStatus({ ...queuedStatus, syncStatus: "SUCCESS", lastSyncCompletedAt: "2026-10-02T12:00:00Z" })
    await act(async () => { await result.current.refetch() })
    await waitFor(() => {
      for (const key of keys) expect(client.getQueryState(key)?.isInvalidated, JSON.stringify(key)).toBe(true)
    })
  })
})

describe("useBpceSessions", () => {
  let clock = Date.UTC(2026, 9, 1, 10)
  /** A later instant, as a status read stamps it. */
  const tick = () => {
    clock += 1_000
    vi.setSystemTime(clock)
    return clock
  }
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"] })
    tick()
  })
  afterEach(() => { vi.useRealTimers() })

  const ACCOUNT_KEYS = [["accounts"], ["dashboard"]]
  const connection = (id: number, syncStatus: string, completedAt: string | null) => ({
    id,
    syncStatus,
    lastSyncCompletedAt: completedAt,
  })

  /** `first` is what the list answers when it is first read, on mount. */
  async function setup(first: ReturnType<typeof connection>[]) {
    const { client, wrapper } = createHarness()
    ACCOUNT_KEYS.forEach(key => client.setQueryData(key, { cached: true }))
    let rows = first
    const listSessions = vi.fn(async () => rows)
    const { result, rerender } = renderHook(
      ({ readAt }) => useBpceSessions("caisseEpargne", listSessions, readAt, true),
      { wrapper, initialProps: { readAt: clock } },
    )
    const read = async (next: ReturnType<typeof connection>[]) => {
      rows = next
      // A status read stamped after the list that was last read.
      rerender({ readAt: tick() })
      await waitFor(() => expect(result.current.data).toEqual(next))
    }
    const invalidated = () => ACCOUNT_KEYS.map(key => client.getQueryState(key)?.isInvalidated)
    await waitFor(() => expect(result.current.data).toEqual(first))
    return { read, invalidated }
  }

  it("refreshes the account views when one connection completes while another stays FAILED", async () => {
    const { read, invalidated } = await setup([
      connection(1, "RUNNING", null),
      connection(2, "FAILED", "2026-10-01T10:00:00Z"),
    ])
    expect(invalidated()).toEqual([false, false])

    // The aggregate stays FAILED, so only the per-connection answer shows the completion.
    await read([connection(1, "SUCCESS", "2026-10-02T10:00:00Z"), connection(2, "FAILED", "2026-10-01T10:00:00Z")])

    await waitFor(() => expect(invalidated()).toEqual([true, true]))
  })

  it("does not refresh for a sync that was already complete when the list was first read", async () => {
    const { read, invalidated } = await setup([connection(1, "SUCCESS", "2026-10-01T10:00:00Z")])
    await read([connection(1, "SUCCESS", "2026-10-01T10:00:00Z")])

    expect(invalidated()).toEqual([false, false])
  })

  it("refreshes for a connection added after the first read and for a newer completion of a known one", async () => {
    const { read, invalidated } = await setup([connection(1, "SUCCESS", "2026-10-01T10:00:00Z")])
    await read([connection(1, "SUCCESS", "2026-10-01T10:00:00Z"), connection(2, "RUNNING", null)])
    expect(invalidated()).toEqual([false, false])

    await read([connection(1, "SUCCESS", "2026-10-01T10:00:00Z"), connection(2, "SUCCESS", "2026-10-02T10:00:00Z")])
    await waitFor(() => expect(invalidated()).toEqual([true, true]))
  })

  it("keeps the list request in flight when the status is read again, and populates from it", async () => {
    const { client, wrapper } = createHarness()
    const answers: Array<(rows: ReturnType<typeof connection>[]) => void> = []
    const listSessions = vi.fn(() => new Promise<ReturnType<typeof connection>[]>(resolve => { answers.push(resolve) }))
    const { result, rerender } = renderHook(
      ({ readAt }) => useBpceSessions("caisseEpargne", listSessions, readAt, true),
      { wrapper, initialProps: { readAt: clock } },
    )
    await waitFor(() => expect(listSessions).toHaveBeenCalledTimes(1))

    // Two more status polls land before the list answers: none may drop the request.
    rerender({ readAt: tick() })
    rerender({ readAt: tick() })
    await act(async () => { answers[0]([connection(1, "SUCCESS", "2026-10-01T10:00:00Z")]) })

    await waitFor(() => expect(result.current.data).toEqual([connection(1, "SUCCESS", "2026-10-01T10:00:00Z")]))
    expect(client.getQueryCache().findAll({ queryKey: ["sync", "caisse-epargne", "sessions"] })).toHaveLength(1)
  })

  it("does not call a list current when a status read lands in the millisecond its request started", async () => {
    const { wrapper } = createHarness()
    const answers: Array<(rows: ReturnType<typeof connection>[]) => void> = []
    const listSessions = vi.fn(() => new Promise<ReturnType<typeof connection>[]>(resolve => { answers.push(resolve) }))
    const { result, rerender } = renderHook(
      ({ readAt }) => useBpceSessions("caisseEpargne", listSessions, readAt, true),
      { wrapper, initialProps: { readAt: clock - 500 } },
    )
    await waitFor(() => expect(listSessions).toHaveBeenCalledTimes(1))

    // The status answers in the same millisecond the list request went out.
    rerender({ readAt: clock })
    await act(async () => { answers[0]([connection(1, "SUCCESS", null)]) })

    expect(result.current.isCurrent).toBe(false)
    await waitFor(() => expect(listSessions).toHaveBeenCalledTimes(2))
    await act(async () => { answers[1]([connection(1, "SUCCESS", null)]) })
    await waitFor(() => expect(result.current.isCurrent).toBe(true))
  })

  it("does not call a list current when its request started before the latest status read", async () => {
    const { wrapper } = createHarness()
    const answers: Array<(rows: ReturnType<typeof connection>[]) => void> = []
    const listSessions = vi.fn(() => new Promise<ReturnType<typeof connection>[]>(resolve => { answers.push(resolve) }))
    const { result, rerender } = renderHook(
      ({ readAt }) => useBpceSessions("caisseEpargne", listSessions, readAt, true),
      { wrapper, initialProps: { readAt: clock } },
    )
    await waitFor(() => expect(listSessions).toHaveBeenCalledTimes(1))

    // A login completes and the status is read again while the first list is in flight.
    rerender({ readAt: tick() })
    tick()
    await act(async () => { answers[0]([connection(1, "SUCCESS", null)]) })

    expect(result.current.isCurrent).toBe(false)
    await waitFor(() => expect(listSessions).toHaveBeenCalledTimes(2))
    await act(async () => { answers[1]([connection(1, "SUCCESS", null), connection(2, "QUEUED", null)]) })
    await waitFor(() => expect(result.current.isCurrent).toBe(true))
    expect(result.current.data).toHaveLength(2)
  })

  it("does not refresh for a connection that fails", async () => {
    const { read, invalidated } = await setup([connection(1, "RUNNING", null)])
    await read([connection(1, "FAILED", "2026-10-02T10:00:00Z")])

    expect(invalidated()).toEqual([false, false])
  })
})
