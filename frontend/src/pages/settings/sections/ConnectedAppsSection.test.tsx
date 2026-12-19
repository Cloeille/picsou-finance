import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'
import type { ConnectedApp } from '@/features/connectedApps/api'

const hooks = vi.hoisted(() => ({ useConnectedApps: vi.fn(), useRevokeConnectedApp: vi.fn() }))

// Real-English lookup: a wrong key path fails the assertion instead of echoing the key.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      const str = typeof value === 'string' ? value : String(opts?.defaultValue ?? key)
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)), str)
    },
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

vi.mock('@/features/connectedApps/hooks', () => hooks)

// zustand stores read localStorage at module evaluation (node 26 jsdom gap).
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
vi.stubGlobal('sessionStorage', memoryStorage())

const { ConnectedAppsSection } = await import('./ConnectedAppsSection')
const { useAppStore } = await import('@/stores/app-store')

const ca = en.connectedApps

const app: ConnectedApp = {
  id: 'app-1',
  clientName: 'Claude',
  scopes: ['accounts:read', 'goals:read', 'goals:write', 'custom:scope'],
  issuedAt: '2026-11-26T10:00:00Z',
  lastUsedAt: null,
}

function mutation(mutate = vi.fn()) {
  return { mutate, reset: vi.fn(), isPending: false, isError: false, error: null }
}

describe('ConnectedAppsSection', () => {
  beforeEach(() => {
    useAppStore.setState({ dateFormat: 'iso' })
    hooks.useConnectedApps.mockReturnValue({ data: [app], isLoading: false })
    hooks.useRevokeConnectedApp.mockReturnValue(mutation())
  })

  it('says what each app may do in words, and when it was connected', () => {
    render(<ConnectedAppsSection />)

    expect(screen.getByText('Read: Accounts, Goals')).toBeInTheDocument()
    // A write scope this version does not know yet still shows, under its own id.
    expect(screen.getByText(`Write & actions: ${en.accessKeys.scopes.goals_write.label}, custom:scope`)).toBeInTheDocument()
    // One a line.
    expect(screen.getByText('Connected on 26-11-2026')).toBeInTheDocument()
    expect(screen.getByText(ca.lastUsedNever)).toBeInTheDocument()
  })

  it('revokes the app the member confirmed, named on its button', async () => {
    const revoke = vi.fn()
    hooks.useRevokeConnectedApp.mockReturnValue(mutation(revoke))
    render(<ConnectedAppsSection />)

    fireEvent.click(screen.getByRole('button', { name: 'Revoke access for Claude' }))
    const confirm = await screen.findByRole('alertdialog', { name: ca.revokeTitle })
    fireEvent.click(within(confirm).getByRole('button', { name: ca.revoke }))
    expect(revoke).toHaveBeenCalledWith('app-1', expect.anything())
  })

  it('says so when no app is connected', () => {
    hooks.useConnectedApps.mockReturnValue({ data: [], isLoading: false })
    render(<ConnectedAppsSection />)
    expect(screen.getByText(ca.empty)).toBeInTheDocument()
  })
})
