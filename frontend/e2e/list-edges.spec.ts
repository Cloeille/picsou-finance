import { test, expect, type Page } from '@playwright/test'
import { setupLocale } from './helpers'

// A clickable row draws a band when hovered. In a card, Astryx's rows reach into the card's
// padding on the sides, but a row at the card's top or bottom kept the whole padding there: the
// band touched the sides and stopped short of the edge, which read as a misplaced box. Each such
// row must keep the same room to the card above or below it as beside it, or none at all when it
// fills the card (the list of Settings' sections).

async function open(page: Page, path: string) {
  await setupLocale(page)
  await page.goto(path)
  await page.waitForLoadState('networkidle')
}

/** "row: top 20 vs side 12" for each clickable row at a card's edge whose margins differ. */
function uneven(page: Page) {
  return page.getByRole('main').evaluate((main) => {
    const problems: string[] = []
    for (const card of main.querySelectorAll<HTMLElement>('.astryx-card')) {
      const box = card.getBoundingClientRect()
      if (box.width === 0) continue
      for (const row of card.querySelectorAll<HTMLElement>('li')) {
        const r = row.getBoundingClientRect()
        if (r.height === 0 || !row.querySelector('a[href], button:not(.astryx-button)')) continue
        const side = r.left - box.left
        const top = r.top - box.top
        const bottom = box.bottom - r.bottom
        const name = (row.textContent ?? '').trim().slice(0, 30)
        // Only a row within a padding's reach of the edge sits at it; the others follow a heading
        // or another block. A row flush with the edge fills the card and takes its corners.
        if (top < 32 && top > 1.5 && Math.abs(top - side) > 2) problems.push(`${name}: top ${top} vs side ${side}`)
        if (bottom < 32 && bottom > 1.5 && Math.abs(bottom - side) > 2) {
          problems.push(`${name}: bottom ${bottom} vs side ${side}`)
        }
      }
    }
    return problems
  })
}

const PAGES = ['/', '/accounts', '/accounts/11', '/budget/envelopes', '/sync', '/settings', '/settings?tab=sync', '/settings?tab=system']

for (const [label, viewport] of [
  ['a phone', { width: 375, height: 812 }],
  ['a desktop', { width: 1280, height: 900 }],
] as const) {
  test.describe(`Rows at a card's edge on ${label}`, () => {
    test.use({ viewport })

    for (const path of PAGES) {
      test(`keep the same room to the card on every side on ${path}`, async ({ page }) => {
        await open(page, path)
        await expect(page.getByRole('main').locator('.astryx-card li').first()).toBeVisible()
        await expect.poll(() => uneven(page)).toEqual([])
      })
    }
  })
}
