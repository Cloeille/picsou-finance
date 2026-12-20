import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { FamilyMemberItem } from '@/features/family/api'
import en from '@/i18n/locales/en.json'
import { escapeRegExp } from '@/test/escape-regexp'
import { SHOWN } from '@/test/visible-text'

// Real-English lookup: a wrong key path fails the assertion instead of echoing the key.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) => {
      const value = key
        .split('.')
        .reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
      const str = typeof value === 'string' ? value : key
      return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replaceAll(`{{${k}}}`, String(v)), str)
    },
  }),
}))

// zustand stores read localStorage/sessionStorage at module evaluation (node 26 jsdom gap).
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
// The menus and dialogs pick their presentation from the pointer; jsdom has no matchMedia.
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

const family = vi.hoisted(() => ({
  listMembers: vi.fn(),
  createMember: vi.fn(),
  deleteMember: vi.fn(),
  generateActivationLink: vi.fn(),
  resetMemberPassword: vi.fn(),
}))
vi.mock('@/features/family/api', () => ({ familyApi: family }))
const sso = vi.hoisted(() => ({ adminUnlinkIdentities: vi.fn(), getInfo: vi.fn() }))
vi.mock('@/features/sso/api', () => ({ ssoApi: sso }))
const { toast } = vi.hoisted(() => ({ toast: { error: vi.fn() } }))
vi.mock('sonner', () => ({ toast }))

const { MembersSection } = await import('./MembersSection')
const { useAuthStore } = await import('@/stores/auth-store')

const m = en.admin.members
const PROVIDER = 'Google'
const UNLINK = m.unlinkSso.replace('{{provider}}', PROVIDER)
const signIn = (methods: string) => `${en.common.labelColon.replace('{{label}}', m.signInLabel)} ${methods}`

function member(overrides: Partial<FamilyMemberItem> & Pick<FamilyMemberItem, 'id' | 'displayName'>): FamilyMemberItem {
  return {
    avatarColor: '#6366f1',
    managed: true,
    hasLogin: true,
    activated: true,
    loginName: overrides.displayName.toLowerCase(),
    mfaEnabled: false,
    hasPassword: false,
    ssoLinked: false,
    ...overrides,
  }
}

// Alice is the signed-in admin; Dora signs in with the provider only, Bob with a password, Carol
// with both; Eve is a profile Alice keeps, without any access.
const ALICE = member({ id: 1, displayName: 'Alice', managed: false, ssoLinked: true })
const DORA = member({ id: 2, displayName: 'Dora', ssoLinked: true })
const BOB = member({ id: 3, displayName: 'Bob', hasPassword: true })
const CAROL = member({ id: 4, displayName: 'Carol', hasPassword: true, ssoLinked: true })
const EVE = member({ id: 5, displayName: 'Eve', hasLogin: false, activated: false, loginName: null })
const MEMBERS = [ALICE, DORA, BOB, CAROL, EVE]

function renderSection() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={queryClient}>
      <MembersSection />
    </QueryClientProvider>,
  )
}

async function row(name: string) {
  const label = await screen.findByText(name)
  const item = label.closest('li')
  if (!item) throw new Error(`no member row for ${name}`)
  return within(item)
}

/** The actions offered for a member, or null when their row has no menu. */
async function menuItems(name: string) {
  const trigger = (await row(name)).queryByRole('button', { name: `Actions for ${name}` })
  if (!trigger) return null
  fireEvent.click(trigger)
  const menu = await screen.findByRole('menu', { name: `Actions for ${name}` })
  return within(menu)
}

async function choose(name: string, action: string) {
  const items = await menuItems(name)
  if (!items) throw new Error(`no actions menu for ${name}`)
  fireEvent.click(await items.findByRole('menuitem', { name: action }))
}

async function openUnlink(name: string) {
  await choose(name, UNLINK)
  return screen.findByRole('alertdialog')
}

beforeEach(() => {
  for (const fn of [...Object.values(family), ...Object.values(sso), toast.error]) fn.mockReset()
  family.listMembers.mockResolvedValue(MEMBERS)
  sso.getInfo.mockResolvedValue({ enabled: true, providerName: PROVIDER })
  useAuthStore.setState({
    user: { username: 'alice', role: 'ADMIN', memberId: ALICE.id, displayName: 'Alice' },
    isAuthenticated: true,
  })
})

describe('MembersSection rows', () => {
  it('says how each member signs in, naming the provider', async () => {
    renderSection()

    expect(await (await row('Dora')).findByText(signIn(PROVIDER))).toBeInTheDocument()
    expect((await row('Bob')).getByText(signIn(m.methodPassword))).toBeInTheDocument()
    expect((await row('Carol')).getByText(signIn(`${m.methodPassword}, ${PROVIDER}`))).toBeInTheDocument()
    expect((await row('Eve')).queryByText(new RegExp(escapeRegExp(m.signInLabel)))).not.toBeInTheDocument()
    expect((await row('Eve')).getByText(m.managedHint)).toBeInTheDocument()
  })

  it('marks the signed-in member and offers them no actions on themselves', async () => {
    renderSection()

    expect((await row('Alice')).getByText(m.you)).toBeInTheDocument()
    expect(await menuItems('Alice')).toBeNull()
  })

  it('falls back to "SSO" when the provider cannot be read', async () => {
    sso.getInfo.mockRejectedValue(new Error('offline'))
    renderSection()

    expect(await (await row('Dora')).findByText(signIn('SSO'))).toBeInTheDocument()
  })
})

describe('MembersSection access links', () => {
  it('says the name is missing rather than greying out Add', async () => {
    renderSection()

    fireEvent.click(await screen.findByRole('button', { name: m.add }))
    const form = await screen.findByRole('dialog', { name: m.add })
    const add = within(form).getByRole('button', { name: en.common.add })
    expect(add).not.toHaveAttribute('aria-disabled')
    fireEvent.click(add)

    expect(within(form).getAllByText(m.nameRequired).length).toBeGreaterThan(0)
    expect(family.createMember).not.toHaveBeenCalled()
    fireEvent.change(within(form).getByRole('textbox', { name: m.displayName }), { target: { value: 'Frank' } })
    expect(within(form).queryByText(m.nameRequired, SHOWN)).not.toBeInTheDocument()
  })

  it('adds a member with their own access and shows the link to pass on', async () => {
    family.createMember.mockResolvedValue(member({ id: 6, displayName: 'Frank', hasLogin: false, activated: false }))
    family.generateActivationLink.mockResolvedValue({ activationLink: '/activate/token-1' })
    renderSection()

    fireEvent.click(await screen.findByRole('button', { name: m.add }))
    const form = await screen.findByRole('dialog', { name: m.add })
    fireEvent.change(within(form).getByRole('textbox', { name: m.displayName }), { target: { value: '  Frank ' } })
    fireEvent.click(within(form).getByRole('button', { name: en.common.add }))

    const link = await screen.findByRole('dialog', { name: m.activationTitle.replace('{{name}}', 'Frank') })
    expect(family.createMember).toHaveBeenCalledWith({ displayName: 'Frank' })
    expect(family.generateActivationLink).toHaveBeenCalledWith(6)
    expect(link).toHaveTextContent(`${window.location.origin}/activate/token-1`)
    fireEvent.click(within(link).getByRole('button', { name: en.common.done }))
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
  })

  it('adds a managed profile without minting a link', async () => {
    family.createMember.mockResolvedValue(member({ id: 6, displayName: 'Frank', hasLogin: false, activated: false }))
    renderSection()

    fireEvent.click(await screen.findByRole('button', { name: m.add }))
    const form = await screen.findByRole('dialog', { name: m.add })
    fireEvent.change(within(form).getByRole('textbox', { name: m.displayName }), { target: { value: 'Frank' } })
    fireEvent.click(within(form).getByRole('radio', { name: new RegExp(escapeRegExp(m.accessManaged)) }))
    fireEvent.click(within(form).getByRole('button', { name: en.common.add }))

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(family.createMember).toHaveBeenCalledWith({ displayName: 'Frank' })
    expect(family.generateActivationLink).not.toHaveBeenCalled()
  })

  it('creates access for a managed profile and shows its activation link', async () => {
    family.generateActivationLink.mockResolvedValue({ activationLink: '/activate/token-2' })
    renderSection()

    await choose('Eve', m.createLogin)

    const link = await screen.findByRole('dialog', { name: m.activationTitle.replace('{{name}}', 'Eve') })
    expect(family.generateActivationLink).toHaveBeenCalledWith(EVE.id)
    expect(link).toHaveTextContent(`${window.location.origin}/activate/token-2`)
  })

  it('resets a password through a link for the member', async () => {
    family.resetMemberPassword.mockResolvedValue({ resetLink: '/activate/token-3' })
    renderSection()

    await choose('Bob', m.resetPassword)

    const link = await screen.findByRole('dialog', { name: m.resetTitle.replace('{{name}}', 'Bob') })
    expect(family.resetMemberPassword).toHaveBeenCalledWith(BOB.id)
    expect(link).toHaveTextContent(`${window.location.origin}/activate/token-3`)
  })
})

describe('MembersSection deletion', () => {
  it('deletes a managed profile after a plain confirmation', async () => {
    family.deleteMember.mockResolvedValue({})
    renderSection()

    await choose('Eve', m.delete)
    const dialog = await screen.findByRole('alertdialog', { name: m.deleteConfirmTitle.replace('{{name}}', 'Eve') })
    family.listMembers.mockResolvedValue([ALICE, DORA, BOB, CAROL])
    fireEvent.click(within(dialog).getByRole('button', { name: m.delete }))

    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(family.deleteMember).toHaveBeenCalledWith(EVE.id)
    await waitFor(() => expect(screen.queryByText('Eve')).not.toBeInTheDocument())
  })

  it('asks for the name before deleting a member who signed in', async () => {
    renderSection()

    await choose('Bob', m.delete)
    const dialog = await screen.findByRole('alertdialog')
    const confirm = within(dialog).getByRole('button', { name: m.delete })
    fireEvent.click(confirm)
    expect(family.deleteMember).not.toHaveBeenCalled()
    // Said under the field rather than by a greyed-out button.
    expect(within(dialog).getAllByText(en.common.confirmPhraseMismatch.replace('{{phrase}}', 'Bob')).length).toBeGreaterThan(0)
  })
})

describe('MembersSection provider unlinking', () => {
  it('offers the unlink only for other members with a linked account', async () => {
    renderSection()

    const unlinkable: boolean[] = []
    for (const { displayName } of MEMBERS) {
      const items = await menuItems(displayName)
      unlinkable.push(items?.queryByRole('menuitem', { name: UNLINK }) != null)
      fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' })
    }
    expect(unlinkable).toEqual([false, true, false, true, false])
  })

  it('unlinks the member after confirmation and shows the refreshed list', async () => {
    sso.adminUnlinkIdentities.mockResolvedValue({})
    renderSection()
    const dialog = await openUnlink('Dora')
    expect(dialog).toHaveAccessibleName(m.unlinkSsoTitle.replace('{{provider}}', PROVIDER).replace('{{name}}', 'Dora'))
    expect(dialog).toHaveAccessibleDescription(m.unlinkSsoDescription.replace('{{provider}}', PROVIDER))
    family.listMembers.mockResolvedValue([ALICE, { ...DORA, ssoLinked: false }, BOB, CAROL, EVE])

    fireEvent.click(within(dialog).getByRole('button', { name: UNLINK }))

    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(sso.adminUnlinkIdentities).toHaveBeenCalledTimes(1)
    expect(sso.adminUnlinkIdentities.mock.calls[0][0]).toBe(DORA.id)
    await waitFor(async () => expect((await row('Dora')).queryByText(signIn(PROVIDER))).not.toBeInTheDocument())
  })

  it('unlinks nothing when the confirmation is cancelled', async () => {
    renderSection()
    const dialog = await openUnlink('Dora')

    fireEvent.click(within(dialog).getByRole('button', { name: en.common.cancel }))

    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    expect(sso.adminUnlinkIdentities).not.toHaveBeenCalled()
  })

  it('lets the confirmation close while the unlink runs, without allowing a second request', async () => {
    sso.adminUnlinkIdentities.mockReturnValue(new Promise(() => {}))
    renderSection()
    const dialog = await openUnlink('Dora')
    const confirm = within(dialog).getByRole('button', { name: UNLINK })

    fireEvent.click(confirm)
    await waitFor(() => expect(confirm).toHaveAttribute('aria-disabled', 'true'))
    fireEvent.click(confirm)
    fireEvent.keyDown(dialog, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())

    const reopened = await openUnlink('Dora')
    expect(within(reopened).getByRole('button', { name: UNLINK })).toHaveAttribute('aria-disabled', 'true')
    expect(sso.adminUnlinkIdentities).toHaveBeenCalledTimes(1)
  })

  it('reports an unlink that fails after its confirmation closed, outside the next member\'s dialog', async () => {
    let failUnlink: (reason: unknown) => void = () => {}
    sso.adminUnlinkIdentities.mockReturnValue(new Promise((_, reject) => { failUnlink = reject }))
    renderSection()
    const dialog = await openUnlink('Dora')
    const confirm = within(dialog).getByRole('button', { name: UNLINK })
    fireEvent.click(confirm)
    await waitFor(() => expect(confirm).toHaveAttribute('aria-disabled', 'true'))
    fireEvent.keyDown(dialog, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    await act(async () => { failUnlink({ response: { status: 500, data: {} } }) })

    expect(toast.error).toHaveBeenCalledWith(
      m.unlinkSsoFailed.replace('{{provider}}', PROVIDER).replace('{{name}}', 'Dora'),
      { description: en.common.errors.serverError },
    )
    const carol = await openUnlink('Carol')
    expect(within(carol).queryByRole('alert')).not.toBeInTheDocument()
    expect(within(carol).getByRole('button', { name: UNLINK })).not.toHaveAttribute('aria-disabled')
  })

  it('leaves the next member\'s confirmation open when an earlier unlink succeeds', async () => {
    let finishUnlink: (value: unknown) => void = () => {}
    sso.adminUnlinkIdentities.mockReturnValue(new Promise(resolve => { finishUnlink = resolve }))
    renderSection()
    const dialog = await openUnlink('Dora')
    const confirm = within(dialog).getByRole('button', { name: UNLINK })
    fireEvent.click(confirm)
    await waitFor(() => expect(confirm).toHaveAttribute('aria-disabled', 'true'))
    fireEvent.keyDown(dialog, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument())
    const carol = await openUnlink('Carol')

    await act(async () => { finishUnlink({}) })

    expect(screen.getByRole('alertdialog')).toBe(carol)
    expect(toast.error).not.toHaveBeenCalled()
  })

  it('keeps the confirmation open with the error when the unlink fails', async () => {
    sso.adminUnlinkIdentities.mockRejectedValue({ response: { status: 500, data: {} } })
    renderSection()
    const dialog = await openUnlink('Dora')

    fireEvent.click(within(dialog).getByRole('button', { name: UNLINK }))

    expect(await within(dialog).findByRole('alert')).toHaveTextContent(en.common.errors.serverError)
    expect(screen.getByRole('alertdialog')).toBeInTheDocument()
  })
})
