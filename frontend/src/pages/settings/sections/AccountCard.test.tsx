import '@testing-library/jest-dom/vitest'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useAppStore } from '@/stores/app-store'

vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => undefined, removeItem: () => undefined })

const mocks = vi.hoisted(() => ({
  changeUsername: vi.fn(),
  setUsername: vi.fn(),
  toast: Object.assign(vi.fn(), { success: vi.fn() }),
}))

vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))
vi.mock('sonner', () => ({ toast: mocks.toast }))
vi.mock('@/features/auth/api', () => ({ authApi: { changeUsername: mocks.changeUsername } }))
vi.mock('@/stores/auth-store', () => ({
  useAuthStore: (selector: (state: object) => unknown) =>
    selector({ user: { username: 'jane', displayName: 'Jane Doe', memberId: 7 }, setUsername: mocks.setUsername }),
}))

const { AccountCard } = await import('./AccountCard')

const PHOTO = 'data:image/png;base64,AAAA'

function openUsernameDialog() {
  fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
  return screen.getByRole('dialog')
}

describe('AccountCard', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    useAppStore.setState({ profilePhotos: {} })
  })

  it('removes the photo at once and puts it back from the notification', () => {
    useAppStore.setState({ profilePhotos: { '7': PHOTO } })
    render(<AccountCard />)

    fireEvent.click(screen.getByRole('button', { name: 'settings.profilePhotoRemove' }))

    expect(useAppStore.getState().profilePhotos['7']).toBeUndefined()
    const [message, options] = mocks.toast.mock.calls[0] as [string, { action: { label: string; onClick: () => void } }]
    expect(message).toBe('settings.profilePhotoRemoved')
    expect(options.action.label).toBe('common.undo')
    act(() => options.action.onClick())
    expect(useAppStore.getState().profilePhotos['7']).toBe(PHOTO)
  })

  it('refuses a username the server would refuse, under the field, without a round trip', () => {
    render(<AccountCard />)
    const dialog = openUsernameDialog()
    const field = within(dialog).getByRole('textbox', { name: 'settings.username' })

    fireEvent.change(field, { target: { value: 'ab' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))
    expect(within(dialog).getByText('settings.usernameTooShort')).toBeInTheDocument()

    fireEvent.change(field, { target: { value: 'jane doe' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))
    expect(within(dialog).getByText('settings.usernameInvalidChars')).toBeInTheDocument()
    expect(mocks.changeUsername).not.toHaveBeenCalled()
  })

  it('says under the field when the username is taken, and saves a free one', async () => {
    mocks.changeUsername.mockRejectedValueOnce({ response: { status: 409 } })
    render(<AccountCard />)
    const dialog = openUsernameDialog()
    const field = within(dialog).getByRole('textbox', { name: 'settings.username' })

    fireEvent.change(field, { target: { value: 'john' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))
    expect(await within(dialog).findByText('settings.usernameTaken')).toBeInTheDocument()

    mocks.changeUsername.mockResolvedValueOnce({})
    fireEvent.change(field, { target: { value: 'jane.doe' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(mocks.setUsername).toHaveBeenCalledWith('jane.doe'))
    expect(mocks.toast.success).toHaveBeenCalledWith('settings.usernameChanged')
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
  })
})
