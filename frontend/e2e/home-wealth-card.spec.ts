import { test, expect, type Page } from '@playwright/test'
import { setupLocale } from './helpers'

// The net worth card ends level with the to-do and month cards beside it. The room that column
// leaves over goes to the curve, never to a blank band under the balance sheet, and the three
// figures of that balance sheet share the card's width instead of bunching at its start.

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
    const grid = label.closest('.grid')!
    const card = grid.closest('.astryx-card')!
    const c = card.getBoundingClientRect()
    const g = grid.getBoundingClientRect()
    return {
      blankBelow: c.bottom - g.bottom,
      rightGap: c.right - g.right,
      cells: [...grid.children].map((cell) => {
        const r = cell.getBoundingClientRect()
        return { left: r.left - c.left, top: r.top - g.top, width: r.width }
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

test('the balance sheet shares the wide net worth card in thirds', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  const sheet = await balanceSheet(page)
  expect(sheet.cells).toHaveLength(3)
  expect(new Set(sheet.cells.map((cell) => cell.top)).size).toBe(1)
  const widths = sheet.cells.map((cell) => cell.width)
  expect(Math.max(...widths) - Math.min(...widths)).toBeLessThan(2)
  expect(sheet.rightGap).toBeLessThanOrEqual(21)
})

test('the monthly repayments take their own row on a phone', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 })
  const sheet = await balanceSheet(page)
  const [owned, owed, repayments] = sheet.cells
  expect(owed.top).toBe(owned.top)
  expect(repayments.top).toBeGreaterThan(owned.top)
  expect(repayments.left).toBe(owned.left)
})
