import { test, expect, type Page } from '@playwright/test'
import { setupLocale } from './helpers'

// The net worth card ends level with the to-do and month cards beside it. The room that column
// leaves over goes to the curve, never to a blank band under the balance sheet, and the balance
// sheet reads as a table: one figure a line, its label at the start and its amount at the end,
// at every width (three figures side by side read as one run of numbers).

async function balanceSheet(page: Page, { tallerTodo = false } = {}) {
  await setupLocale(page)
  await page.goto('/')
  const main = page.getByRole('main')
  const owned = main.getByText('Vous possédez', { exact: true })
  await expect(owned).toBeVisible()
  // Once the curve is drawn, the card has its final height.
  await expect(main.locator('.recharts-responsive-container svg').first()).toBeVisible()
  if (tallerTodo) {
    // The demo's to-do list is short enough for the card to be the taller one. A household with
    // more to do makes the column beside it taller, which is when the blank band showed.
    await main.getByRole('heading', { name: 'À traiter' }).evaluate((heading) => {
      ;(heading.closest('.astryx-card') as HTMLElement).style.minHeight = '640px'
    })
  }
  return owned.evaluate((label) => {
    const table = label.closest('dl')!
    const card = table.closest('.astryx-card')!
    const c = card.getBoundingClientRect()
    const g = table.getBoundingClientRect()
    return {
      blankBelow: c.bottom - g.bottom,
      rightGap: c.right - g.right,
      rows: [...table.children].map((row) => {
        const r = row.getBoundingClientRect()
        const value = row.querySelector('dd')!.getBoundingClientRect()
        return { left: r.left - c.left, top: r.top - g.top, width: r.width, valueRight: value.right - c.left, valueHeight: value.height }
      }),
    }
  })
}

test('a taller column beside the net worth card grows its curve, not a blank band', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  const sheet = await balanceSheet(page, { tallerTodo: true })
  // The card's 20 px padding, and nothing more.
  expect(sheet.blankBelow).toBeLessThanOrEqual(21)
})

for (const width of [1440, 375]) {
  test(`the balance sheet is one figure a line at ${width} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    const sheet = await balanceSheet(page)
    // Owned, owed and the monthly repayments: the demo has a loan.
    expect(sheet.rows).toHaveLength(3)
    // One under the other, across the card's width, amounts ending in one column.
    for (let i = 1; i < sheet.rows.length; i++) expect(sheet.rows[i].top).toBeGreaterThan(sheet.rows[i - 1].top)
    expect(new Set(sheet.rows.map((row) => Math.round(row.left))).size).toBe(1)
    expect(new Set(sheet.rows.map((row) => Math.round(row.valueRight))).size).toBe(1)
    expect(sheet.rightGap).toBeLessThanOrEqual(21)
    // "1 337 € par mois" on one line, even on a phone.
    for (const row of sheet.rows) expect(row.valueHeight).toBeLessThan(32)
  })
}
