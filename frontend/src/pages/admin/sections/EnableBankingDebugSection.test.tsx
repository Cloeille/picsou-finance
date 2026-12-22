import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, it, expect, vi } from 'vitest'
import { render, screen, fireEvent, within } from '@testing-library/react'
import { EnableBankingDebugSection } from './EnableBankingDebugSection'
import { buildEbCallLogExport, RAW_DATA_WARNING } from './ebCallLogExport'
import type { EbCallEntry } from '@/features/admin/api'
import fr from '@/i18n/locales/fr.json'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const lookup = (k: string) =>
        k.split('.').reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], fr)
      const count = typeof opts?.count === 'number' ? opts.count : undefined
      const resolved =
        (count !== undefined ? lookup(`${key}_${count === 1 ? 'one' : 'other'}`) : undefined) ?? lookup(key)
      const str = typeof resolved === 'string' ? resolved : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)), str)
    },
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const ENTRY: EbCallEntry = {
  timestamp: '2026-11-21T09:00:00Z',
  method: 'GET',
  url: 'https://api.enablebanking.com/accounts/uid-synthetic/details',
  requestBody: '',
  responseStatus: 200,
  responseBody: '{"account_id":{"iban":"FR00SYNTHETIC"}}',
}

const FAILED: EbCallEntry = {
  timestamp: '2026-11-21T09:00:05Z',
  method: 'GET',
  url: 'https://api.enablebanking.com/accounts/uid-synthetic/transactions',
  requestBody: '',
  responseStatus: 429,
  responseBody: '{"message":"Too many requests"}',
}

const log = vi.hoisted(() => ({
  data: [] as EbCallEntry[] | undefined,
  isLoading: false,
  isError: false,
  enabled: [] as boolean[],
  refetch: vi.fn(),
  clear: vi.fn(),
}))

vi.mock('@/features/admin/hooks', () => ({
  useEbCallLog: (enabled: boolean) => {
    log.enabled.push(enabled)
    return {
      data: enabled ? log.data : undefined,
      isLoading: enabled && log.isLoading,
      isFetching: false,
      isError: enabled && log.isError,
      refetch: log.refetch,
    }
  },
  useClearEbCallLog: () => ({ mutate: log.clear, isPending: false }),
}))

beforeEach(() => {
  log.data = [FAILED, ENTRY]
  log.isLoading = false
  log.isError = false
  log.enabled = []
  log.refetch.mockReset()
  log.clear.mockReset()
})

function openLog() {
  fireEvent.click(screen.getByRole('button', { name: 'Ouvrir le journal' }))
}

describe('EnableBankingDebugSection', () => {
  it('reads the log only once the panel is open, and counts the exchanges', () => {
    render(<EnableBankingDebugSection />)
    expect(log.enabled.every((e) => !e)).toBe(true)

    openLog()
    expect(log.enabled.at(-1)).toBe(true)
    expect(screen.getByText('2 échanges en mémoire')).toBeInTheDocument()
  })

  it('warns that the calls hold raw bank data before they can be exported', () => {
    render(<EnableBankingDebugSection />)
    openLog()

    const note = screen.getByRole('note')
    expect(note).toHaveTextContent(/IBAN/)
    expect(note).toHaveTextContent(/identifiants de session/)
    expect(note).toHaveTextContent(/avant de le partager/)
  })

  it('shows each call by its path and status, red kept for a failure', () => {
    render(<EnableBankingDebugSection />)
    openLog()

    const [failed, ok] = screen.getAllByRole('listitem')
    expect(within(failed).getByText('GET /accounts/uid-synthetic/transactions')).toBeInTheDocument()
    expect(within(failed).getByText('429')).toBeInTheDocument()
    expect(within(ok).getByText('GET /accounts/uid-synthetic/details')).toBeInTheDocument()
    expect(within(ok).getByText('200')).toBeInTheDocument()
  })

  it('opens one call at a time, with its whole address and its answer', () => {
    render(<EnableBankingDebugSection />)
    openLog()

    // Each row's own toggle: the card title's info button is another collapsed button.
    const [first, second] = screen.getAllByRole('listitem').map((row) => within(row).getByRole('button'))
    expect(screen.queryByText(/FR00SYNTHETIC/)).not.toBeInTheDocument()
    fireEvent.click(second)
    expect(second).toHaveAttribute('aria-expanded', 'true')
    expect(screen.getByText('https://api.enablebanking.com/accounts/uid-synthetic/details')).toBeInTheDocument()
    expect(screen.getByText(/FR00SYNTHETIC/)).toBeInTheDocument()
    // No request body was captured: no empty block for it.
    expect(screen.queryByText('Demande envoyée')).not.toBeInTheDocument()

    fireEvent.click(first)
    expect(second).toHaveAttribute('aria-expanded', 'false')
    expect(screen.queryByText(/FR00SYNTHETIC/)).not.toBeInTheDocument()
  })

  it('refreshes and clears from the panel, and has nothing to clear or export when empty', () => {
    const { unmount } = render(<EnableBankingDebugSection />)
    openLog()
    fireEvent.click(screen.getByRole('button', { name: 'Actualiser' }))
    expect(log.refetch).toHaveBeenCalledTimes(1)
    fireEvent.click(screen.getByRole('button', { name: 'Vider' }))
    expect(log.clear).toHaveBeenCalledTimes(1)
    unmount()

    log.data = []
    render(<EnableBankingDebugSection />)
    openLog()
    expect(screen.getByText(/Aucun échange pour le moment/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Vider' })).toHaveAttribute('aria-disabled', 'true')
    expect(screen.getByRole('button', { name: 'Exporter' })).toHaveAttribute('aria-disabled', 'true')
  })

  it('says so when the log cannot be read', () => {
    log.isError = true
    render(<EnableBankingDebugSection />)
    openLog()
    expect(screen.getByRole('alert')).toHaveTextContent("Le journal n'a pas pu être chargé.")
  })
})

describe('buildEbCallLogExport', () => {
  it('opens the file with the raw-data warning, then the calls', () => {
    const text = buildEbCallLogExport([ENTRY])

    expect(text.startsWith(RAW_DATA_WARNING + '\n\n')).toBe(true)
    expect(RAW_DATA_WARNING).toContain('session ids')
    expect(text).toContain('GET https://api.enablebanking.com/accounts/uid-synthetic/details')
    expect(text).toContain('HTTP 200')
    expect(text).toContain('"iban": "FR00SYNTHETIC"')
    expect(text).not.toContain('>>> REQUEST BODY')
  })
})
