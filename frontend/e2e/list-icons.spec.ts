import { test, expect, type Page } from '@playwright/test'
import { setupLocale } from './helpers'

// A list row's icon takes the list's icon size, 20 px. The home's to-do rows drew theirs at 32 px:
// a Phosphor glyph given no size filled the circle meant to frame it. Every icon in a card's list
// row must stay within the list's size, on a phone as on a desktop.

const LIST_ICON = 20

async function open(page: Page, path: string) {
  await setupLocale(page)
  await page.goto(path)
  await page.waitForLoadState('networkidle')
}

/** "row: 32x32" for each icon in a card's list row drawn larger than the list's icon size. */
function oversized(page: Page) {
  return page.getByRole('main').evaluate((main, max) => {
    const problems: string[] = []
    for (const row of main.querySelectorAll<HTMLElement>('.astryx-card li')) {
      for (const icon of row.querySelectorAll('svg')) {
        const { width, height } = icon.getBoundingClientRect()
        if (width > max + 0.5 || height > max + 0.5) {
          problems.push(`${(row.textContent ?? '').trim().slice(0, 30)}: ${Math.round(width)}x${Math.round(height)}`)
        }
      }
    }
    return problems
  }, LIST_ICON)
}

const PAGES = ['/', '/budget', '/accounts', '/budget/envelopes', '/budget/subscriptions', '/sync', '/settings', '/settings?tab=sync', '/settings?tab=system']

for (const [label, viewport] of [
  ['a phone', { width: 375, height: 812 }],
  ['a desktop', { width: 1280, height: 900 }],
] as const) {
  test.describe(`List row icons on ${label}`, () => {
    test.use({ viewport })

    for (const path of PAGES) {
      test(`stay within the list's icon size on ${path}`, async ({ page }) => {
        await open(page, path)
        await expect(page.getByRole('main').locator('.astryx-card li svg').first()).toBeVisible()
        await expect.poll(() => oversized(page)).toEqual([])
      })
    }
  })
}
