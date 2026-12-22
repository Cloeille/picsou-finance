import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { ALL_SCOPES, scopeI18nKey } from '@/features/accessKeys/scopes'
import en from '@/i18n/locales/en.json'

const KNOWN_SCOPE_KEYS = new Set(ALL_SCOPES.map(scopeI18nKey))
// The standard OpenID scopes the consent page names in its own words, as the locale files hold them.
const STANDARD_SCOPE_KEYS = new Set(Object.keys(en.oauthConsent.standardScopes))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      // A missing key gives its default value, as i18next does.
      const scopeMatch = /^accessKeys\.scopes\.([^.]+)\.(label|desc)$/.exec(key)
      const standardMatch = /^oauthConsent\.standardScopes\.([^.]+)\.(label|desc)$/.exec(key)
      const missing =
        (scopeMatch && !KNOWN_SCOPE_KEYS.has(scopeMatch[1])) ||
        (standardMatch && !STANDARD_SCOPE_KEYS.has(standardMatch[1]))
      if (missing && opts && 'defaultValue' in opts) {
        return String(opts.defaultValue)
      }
      if (opts) {
        return Object.entries(opts).reduce(
          (acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)),
          key,
        )
      }
      return key
    },
  }),
}))

const { getConsentInfo } = vi.hoisted(() => ({ getConsentInfo: vi.fn() }))
vi.mock('@/features/oauthConsent/api', () => ({
  oauthConsentApi: { getConsentInfo },
}))

const { ConsentPage } = await import('./ConsentPage')

function makeClient() {
  return new QueryClient({ defaultOptions: { queries: { retry: false } } })
}

function renderConsentPage(search: string) {
  function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={makeClient()}>
        <MemoryRouter initialEntries={[`/consent${search}`]}>
          <Routes>
            <Route path="/consent" element={children} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    )
  }
  return render(<ConsentPage />, { wrapper: Wrapper })
}

const CONSENT_INFO = {
  clientName: 'Claude Desktop',
  requestedScopes: ['accounts:read', 'transactions:write'],
  state: 'xyz123',
}

describe('ConsentPage', () => {
  beforeEach(() => {
    getConsentInfo.mockReset()
    getConsentInfo.mockResolvedValue(CONSENT_INFO)
  })

  it('renders scopes from a mocked consent-info, labelled via the shared scopes helper', async () => {
    renderConsentPage('?client_id=claude-ai&scope=accounts%3Aread%20transactions%3Awrite&state=xyz123')

    await waitFor(() => expect(getConsentInfo).toHaveBeenCalledWith({
      clientId: 'claude-ai',
      scope: 'accounts:read transactions:write',
      state: 'xyz123',
    }))

    // Scope labels come from features/accessKeys/scopes.ts's i18n-key helper, not a
    // separately-maintained label set — parity is asserted against the real (unmocked) helper.
    expect(
      await screen.findByText(`accessKeys.scopes.${scopeI18nKey('accounts:read')}.label`),
    ).toBeInTheDocument()
    expect(
      screen.getByText(`accessKeys.scopes.${scopeI18nKey('transactions:write')}.label`),
    ).toBeInTheDocument()

    const form = document.querySelector('[data-testid="consent-form"]')!
    expect(form.textContent).not.toContain('accounts:read')
    expect(form.textContent).not.toContain('transactions:write')

    // Every requested scope starts pre-approved.
    const label = (scope: string) => `accessKeys.scopes.${scopeI18nKey(scope)}.label`
    expect(screen.getByLabelText<HTMLInputElement>(label('accounts:read')).checked).toBe(true)
    expect(screen.getByLabelText<HTMLInputElement>(label('transactions:write')).checked).toBe(true)
  })

  it('starts every requested scope ticked and lets the member untick and tick it again', async () => {
    renderConsentPage('?client_id=claude-ai&scope=accounts%3Aread%20transactions%3Awrite&state=xyz123')

    await screen.findByText(`accessKeys.scopes.${scopeI18nKey('accounts:read')}.label`)

    const writeCheckbox = screen.getByLabelText<HTMLInputElement>(`accessKeys.scopes.${scopeI18nKey('transactions:write')}.label`)
    expect(writeCheckbox.checked).toBe(true)

    fireEvent.click(writeCheckbox)
    expect(writeCheckbox.checked).toBe(false)

    fireEvent.click(writeCheckbox)
    expect(writeCheckbox.checked).toBe(true)
  })

  it('Approve submits only the selected scopes, plus client_id and state', async () => {
    renderConsentPage('?client_id=claude-ai&scope=accounts%3Aread%20transactions%3Awrite&state=xyz123')

    await screen.findByText(`accessKeys.scopes.${scopeI18nKey('accounts:read')}.label`)

    // Uncheck one scope before approving — only the remaining one should travel with the form.
    fireEvent.click(screen.getByLabelText(`accessKeys.scopes.${scopeI18nKey('transactions:write')}.label`))

    const form = document.querySelector('[data-testid="consent-form"]') as HTMLFormElement
    expect(form).toHaveAttribute('method', 'post')
    expect(form).toHaveAttribute('action', '/oauth2/authorize')

    let captured: FormData | null = null
    form.addEventListener('submit', (e) => {
      e.preventDefault()
      captured = new FormData(form)
    })

    fireEvent.click(screen.getByRole('button', { name: 'oauthConsent.approve' }))

    expect(captured).not.toBeNull()
    expect(captured!.getAll('scope')).toEqual(['accounts:read'])
    expect(captured!.get('client_id')).toBe('claude-ai')
    expect(captured!.get('state')).toBe('xyz123')
  })

  it('Deny submits the same form with no scope fields', async () => {
    renderConsentPage('?client_id=claude-ai&scope=accounts%3Aread%20transactions%3Awrite&state=xyz123')

    await screen.findByText(`accessKeys.scopes.${scopeI18nKey('accounts:read')}.label`)

    const form = document.querySelector('[data-testid="consent-form"]') as HTMLFormElement
    let captured: FormData | null = null
    form.addEventListener('submit', (e) => {
      e.preventDefault()
      captured = new FormData(form)
    })

    fireEvent.click(screen.getByRole('button', { name: 'oauthConsent.deny' }))

    expect(captured).not.toBeNull()
    expect(captured!.getAll('scope')).toEqual([])
    expect(captured!.get('client_id')).toBe('claude-ai')
  })

  it('falls back to the scope name instead of missing translation keys for a scope Picsou has no words for', async () => {
    getConsentInfo.mockResolvedValueOnce({
      clientName: 'Claude Desktop',
      requestedScopes: ['calendar', 'accounts:read'],
      state: 'xyz123',
    })
    renderConsentPage('?client_id=claude-ai&scope=calendar%20accounts%3Aread&state=xyz123')

    expect(await screen.findByText('calendar')).toBeInTheDocument()
    const form = document.querySelector('[data-testid="consent-form"]')!
    expect(form.textContent).not.toContain('accessKeys.scopes.calendar')
    expect(form.textContent).not.toContain('oauthConsent.standardScopes.calendar')
  })

  it('files openid under identity, never under the write permissions', async () => {
    getConsentInfo.mockResolvedValueOnce({
      clientName: 'Claude Desktop',
      requestedScopes: ['openid', 'transactions:write'],
      state: 'xyz123',
    })
    renderConsentPage('?client_id=claude-ai&scope=openid%20transactions%3Awrite&state=xyz123')

    const identity = await screen.findByRole('group', { name: 'oauthConsent.groupOther' })
    const openid = 'oauthConsent.standardScopes.openid.label'
    expect(within(identity).getByText(openid)).toBeInTheDocument()
    const write = screen.getByRole('group', { name: 'accessKeys.groupWrite' })
    expect(within(write).queryByText(openid)).not.toBeInTheDocument()
  })
})
