import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { AccessKeyCreated } from '@/features/accessKeys/api'
import { escapeRegExp } from '@/test/escape-regexp'

const hooks = vi.hoisted(() => ({
  useAccessKeys: vi.fn(),
  useCreateAccessKey: vi.fn(),
  useRevokeAccessKey: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts && 'count' in opts ? `${key}:${String(opts.count)}` : key,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

vi.mock('@/hooks/use-touch-device', () => ({
  useIsTouchDevice: () => false,
}))

vi.mock('@/features/accessKeys/hooks', () => ({
  useAccessKeys: hooks.useAccessKeys,
  useCreateAccessKey: hooks.useCreateAccessKey,
  useRevokeAccessKey: hooks.useRevokeAccessKey,
}))

vi.mock('@/stores/app-store', () => ({
  useAppStore: (
    selector: (s: { desktopMode: boolean; desktopLockEnabled: boolean; dateFormat: 'dmy' }) => unknown,
  ) => selector({ desktopMode: false, desktopLockEnabled: false, dateFormat: 'dmy' }),
}))

const { AccessKeysSection } = await import('./AccessKeysSection')

const createdResult: AccessKeyCreated = {
  secret: 'psk_syntheticTestSecret0123456789AB',
  key: {
    id: 1,
    name: 'Claude Code',
    keyPrefix: 'psk_synt',
    scopes: ['accounts:read'],
    expiresAt: null,
    lastUsedAt: null,
    revokedAt: null,
    createdAt: '2026-01-15T10:00:00Z',
  },
}

describe('AccessKeysSection MCP quick-connect', () => {
  beforeEach(() => {
    Element.prototype.scrollIntoView = vi.fn()
    hooks.useAccessKeys.mockReturnValue({ data: [], isLoading: false })
    hooks.useCreateAccessKey.mockReturnValue({
      mutate: vi.fn(),
      reset: vi.fn(),
      isPending: false,
      isError: false,
      error: null,
    })
    hooks.useRevokeAccessKey.mockReturnValue({
      mutate: vi.fn(),
      reset: vi.fn(),
      isPending: false,
      isError: false,
      error: null,
    })
  })

  it('wires accessible tabpanels and switches between CLI commands and Claude Desktop JSON', () => {
    render(<AccessKeysSection />)

    // Default tab: Claude Code one-liner inside an accessible tabpanel
    const claudeTab = screen.getByRole('tab', { name: 'Claude Code' })
    const panel = screen.getByRole('tabpanel')
    expect(claudeTab).toHaveAttribute('aria-controls', panel.id)
    expect(within(panel).getByText(/claude mcp add -s user --transport http picsou/)).toBeInTheDocument()

    // Switch to Antigravity
    fireEvent.mouseDown(screen.getByRole('tab', { name: 'Antigravity' }))
    fireEvent.click(screen.getByRole('tab', { name: 'Antigravity' }))
    expect(screen.getByText(/agy mcp add --header "Authorization: Bearer psk_YOUR_KEY" picsou/)).toBeInTheDocument()

    // Switch to Codex and show env-var guidance
    fireEvent.mouseDown(screen.getByRole('tab', { name: 'Codex' }))
    fireEvent.click(screen.getByRole('tab', { name: 'Codex' }))
    expect(screen.getByText(/codex mcp add picsou --url .* --bearer-token-env-var PICSOU_API_KEY/)).toBeInTheDocument()
    expect(screen.getByText('accessKeys.connectCodexHint')).toBeInTheDocument()

    // Switch to Gemini CLI
    fireEvent.mouseDown(screen.getByRole('tab', { name: 'Gemini CLI' }))
    fireEvent.click(screen.getByRole('tab', { name: 'Gemini CLI' }))
    expect(screen.getByText(/gemini mcp add -s user --transport http --header/)).toBeInTheDocument()

    // Switch to Claude Desktop (existing mcp-remote JSON preserved)
    fireEvent.mouseDown(screen.getByRole('tab', { name: 'Claude Desktop' }))
    fireEvent.click(screen.getByRole('tab', { name: 'Claude Desktop' }))
    expect(screen.getByText(/"mcp-remote"/)).toBeInTheDocument()
    expect(screen.getByText('accessKeys.connectDesktopHint')).toBeInTheDocument()
  })

  it('shows pre-filled commands and a Codex env-var hint in the secret dialog, and clears the secret on close', async () => {
    const mutate = vi.fn((_payload, opts?: { onSuccess?: (res: AccessKeyCreated) => void }) => {
      opts?.onSuccess?.(createdResult)
    })
    hooks.useCreateAccessKey.mockReturnValue({
      mutate,
      reset: vi.fn(),
      isPending: false,
      isError: false,
      error: null,
    })

    render(<AccessKeysSection />)

    fireEvent.click(screen.getByRole('button', { name: 'accessKeys.newKey' }))
    const createDialog = await screen.findByRole('dialog')
    fireEvent.change(within(createDialog).getByLabelText('accessKeys.nameLabel'), {
      target: { value: 'Claude Code' },
    })
    fireEvent.click(within(createDialog).getByRole('checkbox', { name: /accessKeys\.scopes\.accounts_read\.label/ }))
    fireEvent.click(within(createDialog).getByRole('button', { name: 'accessKeys.create' }))

    const secretDialog = await screen.findByRole('dialog')
    expect(within(secretDialog).getByText('accessKeys.secretTitle')).toBeInTheDocument()
    expect(within(secretDialog).getByText('accessKeys.connectQuickHint')).toBeInTheDocument()
    expect(
      within(secretDialog).getByText(
        new RegExp(`claude mcp add -s user --transport http picsou .*Authorization: Bearer ${escapeRegExp(createdResult.secret)}`),
      ),
    ).toBeInTheDocument()

    // Switching to Codex updates the quick hint to explain PICSOU_API_KEY instead of claiming pre-fill
    const codexTab = within(secretDialog).getByRole('tab', { name: 'Codex' })
    fireEvent.mouseDown(codexTab)
    fireEvent.click(codexTab)
    expect(within(secretDialog).getByText('accessKeys.connectQuickEnvHint')).toBeInTheDocument()
    const codexPanel = within(secretDialog).getByRole('tabpanel')
    expect(codexPanel.textContent).not.toContain(createdResult.secret)
    expect(codexPanel.textContent).toContain('--bearer-token-env-var PICSOU_API_KEY')

    // Closing the secret dialog removes the one-time secret from the DOM
    fireEvent.click(within(secretDialog).getByRole('button', { name: 'accessKeys.done' }))
    await waitFor(() => {
      expect(screen.queryByText('accessKeys.secretTitle')).not.toBeInTheDocument()
    })
    expect(screen.queryByText(createdResult.secret)).not.toBeInTheDocument()
  })

  it('hides raw technical scope identifiers in the create dialog and supports group select-all / clear', async () => {
    const mutate = vi.fn()
    hooks.useCreateAccessKey.mockReturnValue({
      mutate,
      reset: vi.fn(),
      isPending: false,
      isError: false,
      error: null,
    })

    render(<AccessKeysSection />)

    fireEvent.click(screen.getByRole('button', { name: 'accessKeys.newKey' }))
    const createDialog = await screen.findByRole('dialog')

    // Raw technical slugs must not appear in permission tiles
    expect(within(createDialog).queryByText('accounts:read')).not.toBeInTheDocument()
    expect(within(createDialog).queryByText('sync:read')).not.toBeInTheDocument()
    expect(within(createDialog).queryByText('budget:rules-read')).not.toBeInTheDocument()

    // Selecting all read scopes in one click updates the group action to clear selection
    const selectAllButtons = within(createDialog).getAllByRole('button', { name: 'accessKeys.selectAll' })
    expect(selectAllButtons).toHaveLength(2)
    fireEvent.click(selectAllButtons[0])

    expect(within(createDialog).getByRole('button', { name: 'accessKeys.selectNone' })).toBeInTheDocument()
    fireEvent.change(within(createDialog).getByLabelText('accessKeys.nameLabel'), {
      target: { value: 'Read-only key' },
    })
    fireEvent.click(within(createDialog).getByRole('button', { name: 'accessKeys.create' }))

    expect(mutate).toHaveBeenCalledTimes(1)
    const payload = mutate.mock.calls[0][0] as { name: string; scopes: string[] }
    expect(payload.name).toBe('Read-only key')
    expect(payload.scopes).toContain('accounts:read')
    expect(payload.scopes).toContain('budget:rules-read')
    expect(payload.scopes).not.toContain('accounts:write')

    // Clearing the read group deselects all read scopes again
    fireEvent.click(within(createDialog).getByRole('button', { name: 'accessKeys.selectNone' }))
    expect(within(createDialog).getByRole('button', { name: 'accessKeys.create' })).toBeDisabled()

    // Partial Read + one Write: toggling Read all/none preserves the Write selection
    fireEvent.click(within(createDialog).getByRole('checkbox', { name: /accessKeys\.scopes\.accounts_read\.label/ }))
    fireEvent.click(within(createDialog).getByRole('checkbox', { name: /accessKeys\.scopes\.accounts_write\.label/ }))
    fireEvent.click(within(createDialog).getAllByRole('button', { name: 'accessKeys.selectAll' })[0])
    fireEvent.click(within(createDialog).getByRole('button', { name: 'accessKeys.selectNone' }))
    fireEvent.click(within(createDialog).getByRole('button', { name: 'accessKeys.create' }))

    expect(mutate).toHaveBeenCalledTimes(2)
    const secondPayload = mutate.mock.calls[1][0] as { scopes: string[] }
    expect(secondPayload.scopes).toEqual(['accounts:write'])
  })

  it('uses preset expiration durations (7, 30, 60, 90 days, or never) instead of an optional date field', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-06-01T12:00:00.000Z'))

    const mutate = vi.fn()
    hooks.useCreateAccessKey.mockReturnValue({
      mutate,
      reset: vi.fn(),
      isPending: false,
      isError: false,
      error: null,
    })

    render(<AccessKeysSection />)

    fireEvent.click(screen.getByRole('button', { name: 'accessKeys.newKey' }))
    const createDialog = await screen.findByRole('dialog')

    expect(within(createDialog).queryByText('accessKeys.expiryHint')).not.toBeInTheDocument()
    const expiryTrigger = within(createDialog).getByRole('combobox', { name: 'accessKeys.expiryLabel' })
    expect(expiryTrigger).toHaveTextContent('accessKeys.expiryDays:90')

    fireEvent.change(within(createDialog).getByLabelText('accessKeys.nameLabel'), {
      target: { value: 'MCP Key' },
    })
    fireEvent.click(within(createDialog).getByRole('checkbox', { name: /accessKeys\.scopes\.accounts_read\.label/ }))
    fireEvent.click(within(createDialog).getByRole('button', { name: 'accessKeys.create' }))

    expect(mutate).toHaveBeenCalledTimes(1)
    expect((mutate.mock.calls[0][0] as { expiresAt: string | null }).expiresAt).toBe('2026-08-30T12:00:00.000Z')

    // Open Select and verify all 5 presets exist, then pick 30 days
    fireEvent.keyDown(expiryTrigger, { key: 'ArrowDown' })
    expect(await screen.findByRole('option', { name: 'accessKeys.expiryDays:7' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'accessKeys.expiryDays:60' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'accessKeys.expiryDays:90' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'accessKeys.expiryNever' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('option', { name: 'accessKeys.expiryDays:30' }))

    fireEvent.click(within(createDialog).getByRole('button', { name: 'accessKeys.create' }))
    expect((mutate.mock.calls[1][0] as { expiresAt: string | null }).expiresAt).toBe('2026-07-01T12:00:00.000Z')

    // Switch to Never -> expiresAt: null
    fireEvent.keyDown(expiryTrigger, { key: 'ArrowDown' })
    fireEvent.click(await screen.findByRole('option', { name: 'accessKeys.expiryNever' }))
    fireEvent.click(within(createDialog).getByRole('button', { name: 'accessKeys.create' }))
    expect((mutate.mock.calls[2][0] as { expiresAt: string | null }).expiresAt).toBeNull()
  })

  afterEach(() => {
    vi.useRealTimers()
  })
})
