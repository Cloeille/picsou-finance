import { test, expect } from '@playwright/test'
import { login } from './helpers'

test.describe('Menu navigation', () => {
  test.beforeEach(async ({ page }) => {
    await login(page)
  })

  test('should navigate to Comptes', async ({ page }) => {
    await page.getByRole('link', { name: 'Comptes' }).click()
    await page.waitForURL('**/accounts')
    await expect(page.getByRole('heading', { level: 1, name: 'Comptes' })).toBeVisible()
  })

  test('should navigate to Objectifs', async ({ page }) => {
    await page.getByRole('link', { name: 'Objectifs' }).click()
    await page.waitForURL('**/goals')
    await expect(page.getByRole('heading', { level: 1, name: 'Objectifs' })).toBeVisible()
  })

  // Sync is not a sidebar nav item (it lives in the profile menu, covered by
  // AppSidebar.test.tsx) — check the direct route instead.
  test('should reach Synchronisation via its route', async ({ page }) => {
    await page.goto('/sync')
    await page.waitForURL('**/sync')
    await expect(page.getByRole('heading', { name: 'Synchronisation' })).toBeVisible()
  })

  test('should navigate back home', async ({ page }) => {
    // Go to accounts first
    await page.getByRole('link', { name: 'Comptes' }).click()
    await page.waitForURL('**/accounts')

    // Go back to the dashboard
    await page.getByRole('link', { name: 'Accueil' }).click()
    await page.waitForURL('/')
    await expect(page.getByRole('heading', { level: 1, name: 'Accueil' })).toBeVisible()
  })
})

// Every menu row and every tab carries its name in full, in each language the app ships: the
// longest labels (German, Spanish) are the ones that would be cut first.
// The menu is found by Astryx's public class name and the tab bar by its position, since their
// accessible names change with the language.
const LABEL_CHECKS = [
  ['menu', { width: 1440, height: 900 }, '.astryx-side-nav'],
  ['tab bar', { width: 360, height: 800 }, 'nav.fixed'],
] as const

for (const [where, viewport, selector] of LABEL_CHECKS) {
  for (const locale of ['fr', 'en', 'de', 'es']) {
    test(`the ${where} shows every label in full (${locale})`, async ({ page }) => {
      await page.setViewportSize(viewport)
      await page.addInitScript((locale) => localStorage.setItem('picsou-locale', locale), locale)
      await page.goto('/')

      const nav = page.locator(selector)
      await expect(nav.getByRole('link').first()).toBeVisible()
      // Rows, tabs, More and the account row; the release card clamps its summary on purpose.
      const cut = await nav.evaluate((root) => [...root.querySelectorAll<HTMLElement>('a, button[aria-haspopup]')]
        .flatMap((el) => [...el.querySelectorAll<HTMLElement>('span, div')].filter((t) => t.childElementCount === 0 && t.textContent?.trim()))
        .filter((t) => t.scrollWidth > t.clientWidth + 1 || t.scrollHeight > t.clientHeight + 1)
        .map((t) => t.textContent))
      expect(cut).toEqual([])
    })
  }
}
