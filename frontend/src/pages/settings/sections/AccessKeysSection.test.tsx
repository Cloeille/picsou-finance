import '@testing-library/jest-dom/vitest'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import en from '@/i18n/locales/en.json'
import type { AccessKey, AccessKeyCreated } from '@/features/accessKeys/api'
import { READ_SCOPES } from '@/features/accessKeys/scopes'
import { chooseSelectorOption } from '@/test/astryx-selector'
import { escapeRegExp } from '@/test/escape-regexp'
import { SHOWN } from '@/test/visible-text'

// The page's own address decides the HTTP warning; the rule itself is tested in transport.test.ts.
const transport = vi.hoisted(() => ({ plainHttpRemote: false }))
vi.mock('@/features/accessKeys/transport', () => ({ isPlainHttpRemote: () => transport.plainHttpRemote }))

const hooks = vi.hoisted(() => ({
  useAccessKeys: vi.fn(),
  useCreateAccessKey: vi.fn(),
  useRevokeAccessKey: vi.fn(),
  useDeleteRevokedAccessKey: vi.fn(),
}))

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

vi.mock('@/features/accessKeys/hooks', () => ({
  useAccessKeys: hooks.useAccessKeys,
  useCreateAccessKey: hooks.useCreateAccessKey,
  useRevokeAccessKey: hooks.useRevokeAccessKey,
  useDeleteRevokedAccessKey: hooks.useDeleteRevokedAccessKey,
}))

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
vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
// A mouse, not a phone: the name field takes the focus when the dialog opens.
vi.stubGlobal('matchMedia', (query: string) => ({
  matches: false,
  media: query,
  addEventListener: () => {},
  removeEventListener: () => {},
  addListener: () => {},
  removeListener: () => {},
  onchange: null,
  dispatchEvent: () => false,
}))
Element.prototype.scrollIntoView = vi.fn()

const { AccessKeysSection } = await import('./AccessKeysSection')
const { useAppStore } = await import('@/stores/app-store')

const ak = en.accessKeys

function key(overrides: Partial<AccessKey> = {}): AccessKey {
  return {
    id: 1,
    name: 'Claude Code',
    keyPrefix: 'psk_synt',
    scopes: ['accounts:read', 'dashboard:read'],
    expiresAt: null,
    lastUsedAt: null,
    revokedAt: null,
    createdAt: '2026-01-15T10:00:00Z',
    ...overrides,
  }
}

const createdResult: AccessKeyCreated = {
  secret: 'psk_syntheticTestSecret0123456789AB',
  key: key(),
}

function mutation(mutate = vi.fn()) {
  return { mutate, reset: vi.fn(), isPending: false, isError: false, error: null }
}

async function openCreateDialog() {
  fireEvent.click(screen.getByRole('button', { name: ak.newKey }))
  return screen.findByRole('dialog')
}

/** The read group's "Accounts": the write group has one too, told apart by its group. */
function readAccounts(dialog: HTMLElement) {
  return within(within(dialog).getByRole('group', { name: ak.groupRead })).getByRole('checkbox', { name: 'Accounts' })
}

function selectTab(container: HTMLElement, name: string) {
  const tab = within(container).getByRole('tab', { name })
  fireEvent.mouseDown(tab)
  fireEvent.click(tab)
}

describe('AccessKeysSection', () => {
  beforeEach(() => {
    useAppStore.setState({ desktopMode: false, desktopLockEnabled: false, dateFormat: 'iso' })
    transport.plainHttpRemote = false
    hooks.useAccessKeys.mockReturnValue({ data: [], isLoading: false })
    hooks.useCreateAccessKey.mockReturnValue(mutation())
    hooks.useRevokeAccessKey.mockReturnValue(mutation())
    hooks.useDeleteRevokedAccessKey.mockReturnValue(mutation())
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('describes each key in words, and names the key each revoke button acts on', () => {
    hooks.useAccessKeys.mockReturnValue({
      data: [
        key(),
        key({ id: 2, name: 'Old laptop', scopes: ['goals:read'], revokedAt: '2026-03-02T09:00:00Z' }),
        key({ id: 3, name: 'Trial', scopes: ['prices:read'], expiresAt: '2026-02-01T09:00:00Z' }),
      ],
      isLoading: false,
    })
    render(<AccessKeysSection />)

    // The server's scope ids stay out of sight: the row reads like the permission list.
    expect(screen.getByText('Read: Accounts, Dashboard')).toBeInTheDocument()
    expect(screen.queryByText(/accounts:read/)).not.toBeInTheDocument()

    expect(screen.getByRole('button', { name: 'Revoke the Claude Code key' })).toBeInTheDocument()
    // A revoked key has nothing left to revoke, and says when it stopped working.
    expect(screen.queryByRole('button', { name: 'Revoke the Old laptop key' })).not.toBeInTheDocument()
    expect(screen.getByText(/Revoked on 02-03-2026/)).toBeInTheDocument()
    // An expired key's date is in the past tense.
    expect(screen.getByText(/Expired on 01-02-2026/)).toBeInTheDocument()
    // One fact a line, and a key without an end says nothing of one.
    expect(screen.getByText('Expired on 01-02-2026')).toBeInTheDocument()
    expect(screen.getAllByText('psk_synt…')).toHaveLength(3)
    expect(screen.queryByText(/never expires/i)).not.toBeInTheDocument()
  })

  it('wires the client tabs to their panel and switches between commands and Claude Desktop JSON', () => {
    render(<AccessKeysSection />)

    const panel = screen.getByRole('tabpanel')
    expect(screen.getByRole('tab', { name: 'Claude Code' })).toHaveAttribute('aria-controls', panel.id)
    // The code block splits its text into tokens: read the panel's text, not one node's.
    expect(panel.textContent).toContain('claude mcp add -s user --transport http picsou')

    selectTab(document.body, 'Antigravity')
    expect(screen.getByRole('tabpanel').textContent).toContain('agy mcp add --header "Authorization: Bearer psk_YOUR_KEY" picsou')

    selectTab(document.body, 'Codex')
    expect(screen.getByRole('tabpanel').textContent).toMatch(/codex mcp add picsou --url .* --bearer-token-env-var PICSOU_API_KEY/)
    expect(screen.getByText(ak.connectCodexHint)).toBeInTheDocument()

    selectTab(document.body, 'Gemini CLI')
    expect(screen.getByRole('tabpanel').textContent).toContain('gemini mcp add -s user --transport http --header')

    selectTab(document.body, 'Claude Desktop')
    expect(screen.getByRole('tabpanel').textContent).toContain('"mcp-remote"')
    expect(screen.getByText(ak.connectDesktopHint)).toBeInTheDocument()
  })

  it('warns that a key would travel unencrypted when the page is plain HTTP off this computer', () => {
    const { unmount } = render(<AccessKeysSection />)
    expect(screen.queryByText(ak.connectHttpsWarning)).not.toBeInTheDocument()
    unmount()

    transport.plainHttpRemote = true
    render(<AccessKeysSection />)
    expect(screen.getByText(ak.connectHttpsWarning)).toBeInTheDocument()
    expect(screen.getByText(ak.connectHttpsWarningDetail)).toBeInTheDocument()
  })

  it('ticks a whole group from its own checkbox, which shows a partial group as mixed', async () => {
    const mutate = vi.fn()
    hooks.useCreateAccessKey.mockReturnValue(mutation(mutate))
    render(<AccessKeysSection />)
    const dialog = await openCreateDialog()

    expect(within(dialog).getByLabelText(ak.nameLabel)).toHaveFocus()
    const create = within(dialog).getByRole('button', { name: ak.create })
    fireEvent.change(within(dialog).getByLabelText(ak.nameLabel), { target: { value: 'Read-only key' } })
    // A name alone is not enough: a key without a permission could do nothing. The button stays
    // pressable and says so instead of being greyed out.
    expect(create).not.toHaveAttribute('aria-disabled')
    fireEvent.click(create)
    expect(mutate).not.toHaveBeenCalled()
    expect(within(dialog).getAllByText(ak.scopeRequired).length).toBeGreaterThan(0)

    const readGroup = within(dialog).getByRole('checkbox', { name: ak.groupRead })
    fireEvent.click(readGroup)
    expect(readGroup).toBeChecked()
    expect(within(dialog).getByText(`${READ_SCOPES.length} of ${READ_SCOPES.length}`)).toBeInTheDocument()

    fireEvent.click(readAccounts(dialog))
    expect(readGroup).toBePartiallyChecked()

    // From partial, the group checkbox completes the group rather than emptying it.
    fireEvent.click(readGroup)
    expect(readGroup).toBeChecked()
    fireEvent.click(
      within(within(dialog).getByRole('group', { name: ak.groupWrite })).getByRole('checkbox', {
        name: ak.scopes.accounts_write.label,
      }),
    )
    expect(within(dialog).queryByText(ak.scopeRequired, SHOWN)).not.toBeInTheDocument()
    fireEvent.click(create)
    expect(mutate).toHaveBeenCalledTimes(1)
    const payload = mutate.mock.calls[0][0] as { name: string; scopes: string[] }
    expect(payload.name).toBe('Read-only key')
    expect(payload.scopes).toEqual(expect.arrayContaining([...READ_SCOPES, 'accounts:write']))

    // Emptying the read group keeps the write permission ticked on its own.
    fireEvent.click(readGroup)
    expect(readGroup).not.toBeChecked()
    fireEvent.click(create)
    expect((mutate.mock.calls[1][0] as { scopes: string[] }).scopes).toEqual(['accounts:write'])
  })

  it('offers preset expiry durations, 90 days by default', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-06-01T12:00:00.000Z'))
    const mutate = vi.fn()
    hooks.useCreateAccessKey.mockReturnValue(mutation(mutate))
    render(<AccessKeysSection />)
    const dialog = await openCreateDialog()

    fireEvent.change(within(dialog).getByLabelText(ak.nameLabel), { target: { value: 'MCP Key' } })
    fireEvent.click(readAccounts(dialog))
    const create = () => fireEvent.click(within(dialog).getByRole('button', { name: ak.create }))
    const expiry = () => within(dialog).getByRole('combobox', { name: ak.expiryLabel })

    expect(expiry()).toHaveTextContent('90 days')
    create()
    expect((mutate.mock.calls[0][0] as { expiresAt: string | null }).expiresAt).toBe('2026-08-30T12:00:00.000Z')

    await chooseSelectorOption(expiry, '30 days')
    create()
    expect((mutate.mock.calls[1][0] as { expiresAt: string | null }).expiresAt).toBe('2026-07-01T12:00:00.000Z')

    await chooseSelectorOption(expiry, ak.expiryNever)
    create()
    expect((mutate.mock.calls[2][0] as { expiresAt: string | null }).expiresAt).toBeNull()
  })

  it('shows the new key once, with commands that carry it, and lets only Done put it away', async () => {
    const mutate = vi.fn((_payload, opts?: { onSuccess?: (res: AccessKeyCreated) => void }) => {
      opts?.onSuccess?.(createdResult)
    })
    hooks.useCreateAccessKey.mockReturnValue(mutation(mutate))
    render(<AccessKeysSection />)
    const createDialog = await openCreateDialog()
    fireEvent.change(within(createDialog).getByLabelText(ak.nameLabel), { target: { value: 'Claude Code' } })
    fireEvent.click(readAccounts(createDialog))
    fireEvent.click(within(createDialog).getByRole('button', { name: ak.create }))

    const secretDialog = await screen.findByRole('alertdialog', { name: ak.secretTitle })
    expect(secretDialog.textContent).toContain(createdResult.secret)
    expect(within(secretDialog).getByRole('button', { name: ak.copySecret })).toBeInTheDocument()
    expect(within(secretDialog).getByText(ak.connectQuickHint)).toBeInTheDocument()
    expect(within(secretDialog).getByRole('tabpanel').textContent).toMatch(
      new RegExp(`claude mcp add -s user --transport http picsou .*Authorization: Bearer ${escapeRegExp(createdResult.secret)}`),
    )

    // Codex reads the key from an environment variable: the hint says so, the command omits it.
    selectTab(secretDialog, 'Codex')
    expect(within(secretDialog).getByText(ak.connectQuickEnvHint)).toBeInTheDocument()
    const codexPanel = within(secretDialog).getByRole('tabpanel')
    expect(codexPanel.textContent).not.toContain(createdResult.secret)
    expect(codexPanel.textContent).toContain('--bearer-token-env-var PICSOU_API_KEY')

    // Escape would lose a secret shown only once: the dialog stays.
    fireEvent.keyDown(secretDialog, { key: 'Escape' })
    expect(screen.getByRole('alertdialog', { name: ak.secretTitle })).toBeInTheDocument()

    fireEvent.click(within(secretDialog).getByRole('button', { name: ak.done }))
    await waitFor(() => {
      expect(screen.queryByRole('alertdialog', { name: ak.secretTitle })).not.toBeInTheDocument()
    })
    expect(document.body.textContent).not.toContain(createdResult.secret)
  })

  it('copies the server address and says so', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined)
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true })
    render(<AccessKeysSection />)

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: ak.copyEndpoint }))
    })
    expect(writeText).toHaveBeenCalledWith(`${window.location.origin}/mcp`)
    expect(screen.getByRole('button', { name: en.common.copied })).toBeInTheDocument()
  })

  it('revokes the key the member confirmed', async () => {
    const revoke = vi.fn()
    hooks.useAccessKeys.mockReturnValue({ data: [key({ id: 7 })], isLoading: false })
    hooks.useRevokeAccessKey.mockReturnValue(mutation(revoke))
    render(<AccessKeysSection />)

    fireEvent.click(screen.getByRole('button', { name: 'Revoke the Claude Code key' }))
    const confirm = await screen.findByRole('alertdialog', { name: ak.revokeTitle })
    fireEvent.click(within(confirm).getByRole('button', { name: ak.revoke }))
    expect(revoke).toHaveBeenCalledWith(7, expect.anything())
  })

  it('offers to delete a revoked key only, and deletes the one the member confirmed', async () => {
    const remove = vi.fn()
    const revoke = vi.fn()
    hooks.useAccessKeys.mockReturnValue({
      data: [
        key({ id: 7 }),
        key({ id: 8, name: 'Old laptop', revokedAt: '2026-03-02T09:00:00Z' }),
        key({ id: 9, name: 'Trial', expiresAt: '2026-02-01T09:00:00Z' }),
      ],
      isLoading: false,
    })
    hooks.useRevokeAccessKey.mockReturnValue(mutation(revoke))
    hooks.useDeleteRevokedAccessKey.mockReturnValue(mutation(remove))
    render(<AccessKeysSection />)

    // The server refuses to delete a key that is not revoked: neither row may offer it.
    expect(screen.queryByRole('button', { name: 'Delete the Claude Code key' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Delete the Trial key' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Delete the Old laptop key' }))
    const confirm = await screen.findByRole('alertdialog', { name: ak.deleteTitle })
    expect(remove).not.toHaveBeenCalled()
    fireEvent.click(within(confirm).getByRole('button', { name: en.common.delete }))
    expect(remove).toHaveBeenCalledWith(8, expect.anything())
    expect(revoke).not.toHaveBeenCalled()
  })
})
