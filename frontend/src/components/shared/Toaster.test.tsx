import '@testing-library/jest-dom/vitest'
import { act, cleanup, render, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { toast } from 'sonner'
import { Toaster } from '@/components/shared/Toaster'
import { applyTheme } from '@/lib/theme'
import indexCss from '@/index.css?raw'

function setOsDarkMode(dark: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: dark && query === '(prefers-color-scheme: dark)',
    media: query,
    onchange: null,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    addListener: vi.fn(),
    removeListener: vi.fn(),
    dispatchEvent: () => false,
  }))
}

async function renderToaster() {
  const { container } = render(<Toaster />)
  act(() => { toast('Theme notification', { duration: Infinity }) })
  await waitFor(() => {
    expect(container.querySelector('[data-sonner-toaster]')).toBeInTheDocument()
    expect(within(container).getByText('Theme notification')).toBeInTheDocument()
  })
  return container.querySelector('[data-sonner-toaster]')
}

beforeEach(() => {
  document.documentElement.classList.remove('dark')
  vi.stubGlobal('localStorage', { setItem: vi.fn() })
  setOsDarkMode(false)
})

afterEach(() => {
  cleanup()
  toast.dismiss()
  document.documentElement.classList.remove('dark')
  vi.unstubAllGlobals()
})

describe('Toaster theme', () => {
  it.each([
    { theme: 'dark' as const, osDark: false },
    { theme: 'light' as const, osDark: true },
  ])('uses the app $theme palette when OS dark mode is $osDark', async ({ theme, osDark }) => {
    setOsDarkMode(osDark)
    applyTheme(theme)

    const toaster = await renderToaster()

    await waitFor(() => {
      expect(toaster).toHaveAttribute('data-sonner-theme', theme)
    })
  })

  it('follows live theme changes, including a return to the system palette', async () => {
    setOsDarkMode(true)
    applyTheme('system')
    const toaster = await renderToaster()

    await waitFor(() => expect(toaster).toHaveAttribute('data-sonner-theme', 'dark'))

    await act(async () => applyTheme('light'))
    await waitFor(() => expect(toaster).toHaveAttribute('data-sonner-theme', 'light'))

    await act(async () => applyTheme('dark'))
    await waitFor(() => expect(toaster).toHaveAttribute('data-sonner-theme', 'dark'))

    await act(async () => applyTheme('light'))
    await waitFor(() => expect(toaster).toHaveAttribute('data-sonner-theme', 'light'))

    await act(async () => applyTheme('system'))
    await waitFor(() => expect(toaster).toHaveAttribute('data-sonner-theme', 'dark'))
  })
})

describe('Toaster placement', () => {
  // The tab bar of phones and tablets is fixed to the bottom below 1024 px; Sonner's own 16 and
  // 24 px offsets put a notice, and its Undo button, over the bar's labels.
  it('keeps notices above the tab bar below 1024 px', async () => {
    const toaster = await renderToaster()
    const style = toaster?.getAttribute('style') ?? ''
    expect(style).toContain('--offset-bottom: var(--picsou-toast-bottom)')
    expect(style).toContain('--mobile-offset-bottom: var(--picsou-toast-bottom-phone)')

    const css = indexCss.replace(/\s+/g, ' ')
    expect(css).toMatch(/@media \(width < 64rem\) \{ :root \{ --picsou-toast-bottom: calc\(3\.5rem \+ 1px \+ 1rem \+ env\(safe-area-inset-bottom\)\);/)
    expect(css).toContain('--picsou-toast-bottom-phone: var(--picsou-toast-bottom);')
  })
})
