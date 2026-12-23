import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useAppStore } from '@/stores/app-store'

const storage = new Map<string, string>()
vi.stubGlobal('localStorage', {
  getItem: (key: string) => storage.get(key) ?? null,
  setItem: (key: string, value: string) => void storage.set(key, value),
  removeItem: (key: string) => void storage.delete(key),
})
vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener: () => undefined, removeEventListener: () => undefined }))

const i18n = vi.hoisted(() => ({ language: 'fr', changeLanguage: vi.fn() }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key, i18n }) }))

const { AppearanceSection } = await import('./AppearanceSection')

const group = (name: string) => screen.getByRole('radiogroup', { name })

describe('AppearanceSection', () => {
  beforeEach(() => {
    storage.clear()
    i18n.changeLanguage.mockClear()
    useAppStore.setState({ desktopMode: false, dateFormat: 'locale', christmasMode: 'snowing' })
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('applies a theme as it is picked, and keeps it for the next visit', () => {
    render(<AppearanceSection />)
    expect(within(group('settings.theme')).getByRole('radio', { name: 'settings.themeSystem' })).toBeChecked()

    fireEvent.click(within(group('settings.theme')).getByRole('radio', { name: 'settings.themeDark' }))

    expect(document.documentElement).toHaveClass('dark')
    expect(document.documentElement.dataset.theme).toBe('dark')
    expect(storage.get('theme')).toBe('dark')
  })

  it('switches the language and the date format from their own controls', () => {
    render(<AppearanceSection />)

    expect(within(group('settings.language')).getAllByRole('radio').map((r) => r.textContent)).toEqual(['FR', 'EN', 'DE', 'ES'])
    fireEvent.click(within(group('settings.language')).getByRole('radio', { name: 'DE' }))
    expect(i18n.changeLanguage).toHaveBeenCalledWith('de')

    fireEvent.click(within(group('settings.dateFormat')).getByRole('radio', { name: 'settings.dateFormatIso' }))
    expect(useAppStore.getState().dateFormat).toBe('iso')
  })

  it('offers advanced mode in the desktop app only', () => {
    const { rerender } = render(<AppearanceSection />)
    expect(screen.queryByRole('switch', { name: 'desktop.advancedMode.title' })).not.toBeInTheDocument()

    useAppStore.setState({ desktopMode: true, advancedMode: false })
    rerender(<AppearanceSection />)
    fireEvent.click(screen.getByRole('switch', { name: 'desktop.advancedMode.title' }))
    expect(useAppStore.getState().advancedMode).toBe(true)
  })

  it('removes the Christmas mode and brings it back, snow included', () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(2026, 11, 16, 10))
    render(<AppearanceSection />)
    const christmas = screen.getByRole('switch', { name: 'christmas.mode' })
    expect(christmas).toBeChecked()

    fireEvent.click(christmas)
    expect(useAppStore.getState().christmasMode).toBe('off')
    expect(christmas).not.toBeChecked()

    fireEvent.click(christmas)
    expect(useAppStore.getState().christmasMode).toBe('snowing')
  })

  it('leaves the Christmas switch out of season', () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(2027, 1, 10, 10))
    render(<AppearanceSection />)
    expect(screen.queryByRole('switch', { name: 'christmas.mode' })).not.toBeInTheDocument()
  })
})
