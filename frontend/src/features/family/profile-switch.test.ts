import { MutationObserver, onlineManager, QueryClient, QueryObserver, type QueryKey } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { resetClientState } from '@/lib/reset-client-state'
import { ANY_PROFILE, readAsNewProfile } from './profile-switch'

/** The notices on screen, by id, as sonner keeps them. */
const shown = vi.hoisted(() => new Set<string>())
const toast = vi.hoisted(() => ({
  getToasts: () => [...shown].map((id) => ({ id })),
  dismiss: vi.fn((id: string) => { shown.delete(id) }),
  error: vi.fn((_: unknown, { id }: { id: string }) => { shown.add(id) }),
}))
vi.mock('sonner', () => ({ toast }))

/** Reads that answer when the test says so, each for the member shown when it was sent. */
function server() {
  const sent: { member: string; answer: () => void; fail: () => void }[] = []
  let member = 'A'
  return {
    sent,
    show: (next: string) => { member = next },
    read: () => new Promise<string>((resolve, reject) => {
      const of = member
      sent.push({ member: of, answer: () => resolve(`figures of ${of}`), fail: () => reject(new Error('504')) })
    }),
  }
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0))

describe('readAsNewProfile', () => {
  let queryClient: QueryClient
  let bank: ReturnType<typeof server>

  beforeEach(() => {
    queryClient = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 60_000 } } })
    bank = server()
    shown.clear()
    toast.error.mockClear()
  })

  const open = (queryKey: QueryKey) => {
    const view = new QueryObserver<string>(queryClient, { queryKey, queryFn: bank.read })
    const close = view.subscribe(() => {})
    return { figures: () => view.getCurrentResult().data, close }
  }
  const switchTo = (member: string) => {
    bank.show(member)
    readAsNewProfile(queryClient)
  }

  it("drops the previous member's figures at once, and shows none when the next read fails", async () => {
    const accounts = open(['accounts'])
    bank.sent[0].answer()
    await settle()
    expect(accounts.figures()).toBe('figures of A')

    switchTo('B')
    expect(accounts.figures()).toBeUndefined()
    bank.sent[1].fail()
    await settle()
    expect(bank.sent[1].member).toBe('B')
    expect(accounts.figures()).toBeUndefined()
  })

  it('ignores a first read sent before the switch', async () => {
    const accounts = open(['accounts'])
    switchTo('B')
    bank.sent[0].answer()
    await settle()
    expect(accounts.figures()).toBeUndefined()
    bank.sent[1].answer()
    await settle()
    expect(accounts.figures()).toBe('figures of B')
  })

  it.each([
    [['me', 'profile']], [['family', 'sharing', 'ACCOUNT']], [['family', 'dashboard']], [['peer-loan', 7]],
    [['admin', 'members']], [['mfa', 'status']], [['a-view-added-later']],
  ])('drops %j, which a page would show or save under the next member', (queryKey) => {
    queryClient.setQueryData(queryKey, 'of A')
    switchTo('B')
    expect(queryClient.getQueryData(queryKey)).toBeUndefined()
  })

  it('ignores the late answer of a page left before the switch', async () => {
    const left = open(['dashboard'])
    left.close()
    switchTo('B')
    bank.sent[0].answer()
    await settle()
    expect(queryClient.getQueryData(['dashboard'])).toBeUndefined()
  })

  it('holds on the way back, with both late answers', async () => {
    const accounts = open(['accounts'])
    bank.sent[0].answer()
    await settle()
    switchTo('B')
    switchTo('A')
    bank.sent[1].answer()
    await settle()
    expect(accounts.figures()).toBeUndefined()
    bank.sent[2].answer()
    await settle()
    expect(accounts.figures()).toBe('figures of A')
  })

  it.each([[['family', 'members']], [['session-probe']], [['setup', 'status']], [['telemetry', 'config']]])(
    'keeps %j while it is read again: the frame of the app stands on it',
    (queryKey) => {
      queryClient.setQueryData(queryKey, 'instance')
      switchTo('B')
      expect(queryClient.getQueryData(queryKey)).toBe('instance')
    },
  )

  it('closes the notices, whose Undo would write for the next member', () => {
    shown.add('saved, Undo')
    switchTo('B')
    expect([...shown]).toEqual([])
  })

  it('never sends for the next member a save held back without a network, and says so', async () => {
    const send = vi.fn().mockResolvedValue(undefined)
    onlineManager.setOnline(false)
    try {
      void new MutationObserver(queryClient, { mutationFn: send }).mutate(undefined)
      await settle()
      switchTo('B')
      expect(toast.error).toHaveBeenCalledTimes(1)
      onlineManager.setOnline(true)
      await queryClient.resumePausedMutations()
      await settle()
      expect(send).not.toHaveBeenCalled()
    } finally {
      onlineManager.setOnline(true)
    }
  })

  it('says once that an action already sent has failed, however often the profile changes meanwhile', async () => {
    let fail = () => {}
    const send = () => new Promise<void>((_, reject) => { fail = () => reject(new Error('500')) })
    new MutationObserver(queryClient, { mutationFn: send }).mutate().catch(() => {})
    await settle()
    switchTo('B')
    switchTo('A')
    expect(toast.error).not.toHaveBeenCalled()
    fail()
    await vi.waitFor(() => expect(toast.error).toHaveBeenCalledTimes(1))
  })

  it("closes the notice an action already sent raises once it succeeds, and none of the next member's", async () => {
    let end = () => {}
    const send = () => new Promise<void>((resolve) => { end = resolve })
    void new MutationObserver(queryClient, { mutationFn: send }).mutate().then(() => shown.add('Undo of A'))
    await settle()
    switchTo('B')
    shown.add('Undo of B')
    shown.add('profile-switch')
    end()
    await settle()
    await settle()
    expect([...shown]).toEqual(['Undo of B', 'profile-switch'])
    expect(toast.error).not.toHaveBeenCalled()
  })

  it('leaves alone an action that does not depend on the profile, such as logging out', async () => {
    const send = vi.fn().mockResolvedValue(undefined)
    onlineManager.setOnline(false)
    try {
      const logout = new MutationObserver(queryClient, { mutationFn: send, meta: ANY_PROFILE }).mutate(undefined)
      await settle()
      switchTo('B')
      onlineManager.setOnline(true)
      await queryClient.resumePausedMutations()
      await logout
      expect(send).toHaveBeenCalledTimes(1)
      expect(toast.error).not.toHaveBeenCalled()
    } finally {
      onlineManager.setOnline(true)
    }
  })

  it('leaves nothing of the previous user after a logout, a late answer included', async () => {
    const accounts = open(['accounts'])
    accounts.close()
    vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {}, removeItem: () => {} })
    resetClientState(queryClient)
    vi.unstubAllGlobals()
    bank.show('B')
    bank.sent[0].answer()
    await settle()
    const next = open(['accounts'])
    expect(next.figures()).toBeUndefined()
    bank.sent[1].answer()
    await settle()
    expect(next.figures()).toBe('figures of B')
  })
})
