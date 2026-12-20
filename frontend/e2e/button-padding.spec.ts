import { test, expect, type Locator, type Page } from '@playwright/test'
import { login, setupLocale } from './helpers'

// Astryx list rows put the action on an inner control that wraps only the label. A click on the
// row's padding used to miss that control on a mouse. Astryx buttons already fill their box; the
// same padding click is checked so a later regression on either surface fails here.

async function paddingPoint(target: Locator) {
  const box = await target.boundingBox()
  if (!box) throw new Error('the control has no box')
  // Inside the visible box, clear of a 10 px corner radius, and off the label in the middle.
  return { x: box.x + 6, y: box.y + box.height / 2, box }
}

async function expectClickMissesLabel(target: Locator, point: { x: number; y: number }) {
  // A list row's action is the inner link or button; an Astryx button's label is its text span.
  const innerAction = target.locator(':scope > a, :scope > button').first()
  const label = (await innerAction.count())
    ? innerAction
    : target.locator('span').filter({ hasText: /\S/ }).last()
  const box = await label.boundingBox()
  if (!box) throw new Error('the label has no box')
  const onLabel =
    point.x >= box.x && point.x <= box.x + box.width && point.y >= box.y && point.y <= box.y + box.height
  expect(onLabel, 'the padding click must land off the label').toBe(false)
}

async function openSettings(page: Page) {
  await login(page)
  await page.goto('/settings')
  await expect(page.getByRole('main').getByRole('link', { name: 'Apparence' })).toBeVisible()
}

test('a settings row opens from a click on its padding, not only its label', async ({ page }) => {
  await openSettings(page)
  const row = page.getByRole('main').locator('.astryx-item').filter({ hasText: 'Apparence' }).first()
  const point = await paddingPoint(row)
  await expectClickMissesLabel(row, point)
  await page.mouse.click(point.x, point.y)
  await expect(page).toHaveURL(/\/settings\?tab=appearance/)
  await expect(page.getByRole('heading', { level: 1, name: 'Apparence' })).toBeVisible()
})

test('an Astryx button fires from a click on its padding, not only its label', async ({ page }) => {
  await login(page)
  const sync = page.getByRole('button', { name: 'Synchroniser' })
  await expect(sync).toBeVisible()
  const point = await paddingPoint(sync)
  await expectClickMissesLabel(sync, point)
  await page.mouse.click(point.x, point.y)
  await expect(page.getByRole('dialog')).toBeVisible()
})

test.describe('on a touch screen', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true })

  test('a settings row opens from a tap on its padding', async ({ page }) => {
    await setupLocale(page)
    await page.goto('/settings')
    const row = page.getByRole('main').locator('.astryx-item').filter({ hasText: 'Apparence' }).first()
    await expect(row).toBeVisible()
    const point = await paddingPoint(row)
    await expectClickMissesLabel(row, point)
    await page.touchscreen.tap(point.x, point.y)
    await expect(page).toHaveURL(/\/settings\?tab=appearance/)
  })
})
