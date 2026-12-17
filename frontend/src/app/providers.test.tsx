import '@testing-library/jest-dom/vitest'
import { act, render, screen } from '@testing-library/react'
import { useLocale } from '@astryxdesign/core/i18n'
import { afterAll, describe, expect, it, vi } from 'vitest'
import { DEFAULT_LOCALE } from '@/i18n/locales'

// Pin detection to French before i18next loads (see i18n/lazy-locales.test.ts).
vi.stubGlobal('localStorage', {
  getItem: (key: string) => (key === 'picsou-locale' ? DEFAULT_LOCALE.code : null),
  setItem: () => {},
  removeItem: () => {},
})

const { default: i18n, i18nReady } = await import('@/i18n')
const { Providers } = await import('./providers')
await i18nReady

function AstryxLocale() {
  return <span data-testid="astryx-locale">{useLocale()}</span>
}

afterAll(async () => {
  document.documentElement.classList.remove('dark')
  await i18n.changeLanguage(DEFAULT_LOCALE.code)
  vi.unstubAllGlobals()
})

describe('Providers: Astryx root', () => {
  it('themes the page with Picsou and follows the dark class lib/theme.ts writes', async () => {
    render(<Providers><AstryxLocale /></Providers>)
    const html = document.documentElement
    // The root Theme writes both on <html>, so portalled Astryx content is themed too.
    expect(html).toHaveAttribute('data-astryx-theme', 'picsou')
    expect(html).toHaveAttribute('data-theme', 'light')

    await act(async () => {
      html.classList.add('dark')
    })
    expect(html).toHaveAttribute('data-theme', 'dark')
  })

  it("speaks the app's language, its Astryx strings arriving with the app's", async () => {
    render(<Providers><AstryxLocale /></Providers>)
    expect(screen.getByTestId('astryx-locale')).toHaveTextContent('fr-FR')

    await act(async () => {
      await i18n.changeLanguage('de')
    })
    expect(screen.getByTestId('astryx-locale')).toHaveTextContent('de-DE')
  })
})
