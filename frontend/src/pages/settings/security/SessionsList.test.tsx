import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { SessionItem } from '@/features/mfa/api'
import { useAppStore } from '@/stores/app-store'
import { escapeRegExp } from '@/test/escape-regexp'

const mocks = vi.hoisted(() => ({
  revokeMutate: vi.fn(),
  revokeOthersMutateAsync: vi.fn(),
}))

const sessions: SessionItem[] = [
  {
    id: 1,
    current: true,
    trustedFor2fa: true,
    userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Safari/605.1.15',
    ipPrefix: '192.0.2.',
    createdAt: '2026-12-01T10:00:00Z',
    lastUsedAt: '2026-12-02T10:00:00Z',
    expiresAt: '2027-01-01T10:00:00Z',
  },
  {
    id: 2,
    current: false,
    trustedFor2fa: false,
    userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1',
    ipPrefix: '198.51.100.',
    createdAt: '2026-12-01T08:00:00Z',
    lastUsedAt: '2026-12-02T09:00:00Z',
    expiresAt: '2027-01-01T08:00:00Z',
  },
  {
    id: 3,
    current: false,
    trustedFor2fa: false,
    userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0',
    ipPrefix: '203.0.113.',
    createdAt: '2026-11-20T08:00:00Z',
    lastUsedAt: '2026-11-28T09:00:00Z',
    expiresAt: '2027-02-18T08:00:00Z',
  },
]
// What the list hook returns; a test may show fewer devices.
let shown = sessions

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: 'en' },
  }),
}))

vi.mock('@/features/mfa/hooks', () => ({
  useSessions: () => ({ data: shown, isLoading: false }),
  useRevokeSession: () => ({ mutate: mocks.revokeMutate, isPending: false, variables: undefined }),
  useRevokeAllSessionsExceptCurrent: () => ({
    mutateAsync: mocks.revokeOthersMutateAsync,
    isPending: false,
  }),
}))

const { SessionsList } = await import('./SessionsList')

describe('SessionsList', () => {
  beforeEach(() => {
    useAppStore.setState({ dateFormat: 'locale' })
    shown = sessions
    mocks.revokeMutate.mockReset()
    mocks.revokeOthersMutateAsync.mockReset().mockResolvedValue(undefined)
  })

  // The member chose a date format in Profile; the devices list writes its dates in it, as the
  // sign-in methods above it do, not in the browser's own locale format.
  it("writes each device's last use in the member's date format", () => {
    useAppStore.setState({ dateFormat: 'iso' })
    render(<SessionsList />)

    const used = new Date(sessions[0].lastUsedAt)
    const two = (n: number) => String(n).padStart(2, '0')
    const expected = `${two(used.getDate())}-${two(used.getMonth() + 1)}-${used.getFullYear()} ${two(used.getHours())}:${two(used.getMinutes())}`
    expect(screen.getAllByText(new RegExp(escapeRegExp(expected))).length).toBeGreaterThan(0)
  })

  it('requires confirmation before revoking all other sessions', async () => {
    render(<SessionsList />)

    fireEvent.click(screen.getByRole('button', { name: 'settings.sessionsRevokeAllOthers' }))
    expect(mocks.revokeOthersMutateAsync).not.toHaveBeenCalled()
    expect(screen.getByText('settings.sessionsRevokeAllOthersTitle')).toBeInTheDocument()

    const confirmButtons = screen.getAllByRole('button', { name: 'settings.sessionsRevokeAllOthers' })
    fireEvent.click(confirmButtons[confirmButtons.length - 1])
    await waitFor(() => expect(mocks.revokeOthersMutateAsync).toHaveBeenCalledTimes(1))
  })

  it('names each device by its browser and system, a phone as such', () => {
    render(<SessionsList />)

    expect(screen.getByText('Safari · macOS')).toBeInTheDocument()
    // Its user agent says "like Mac OS X": the phone must not read as a Mac.
    expect(screen.getByText('Safari · iOS')).toBeInTheDocument()
  })

  it('keeps the button for all the others to two other devices or more', () => {
    shown = sessions.slice(0, 2)
    render(<SessionsList />)

    expect(screen.getByRole('button', { name: 'settings.sessionsRevokeDevice' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'settings.sessionsRevokeAllOthers' })).not.toBeInTheDocument()
  })
})
