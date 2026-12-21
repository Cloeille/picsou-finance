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

async function truncateTitle(title: Locator) {
  await title.evaluate((node) => {
    node.style.maxWidth = '36px'
    node.style.width = '36px'
  })
  await expect.poll(() => title.evaluate((node) => node.scrollWidth > node.offsetWidth)).toBe(true)
}

async function hoverTooltip(page: Page, title: Locator, text: string) {
  // Astryx measures truncation after layout and opens the tooltip on a later hover.
  await expect(async () => {
    await page.mouse.move(0, 0)
    await title.hover()
    await expect(page.getByRole('tooltip')).toHaveText(text, { timeout: 1500 })
  }).toPass({ timeout: 8000 })
}

async function pointerTarget(locator: Locator) {
  return locator.evaluate((node) => {
    const box = node.getBoundingClientRect()
    const hit = document.elementFromPoint(box.left + Math.min(8, box.width / 2), box.top + box.height / 2)
    return {
      self: hit === node || node.contains(hit),
      owner: hit instanceof Element && hit.hasAttribute('data-astryx-focus-owner'),
    }
  })
}

async function dragSelect(page: Page, locator: Locator) {
  const box = await locator.boundingBox()
  if (!box) throw new Error('the text has no box')
  const y = box.y + box.height / 2
  await page.mouse.move(box.x + 1, y)
  await page.mouse.down()
  await page.mouse.move(box.x + Math.max(4, box.width - 1), y, { steps: 16 })
  await page.mouse.up()
  return page.evaluate(() => window.getSelection()?.toString() ?? '')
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

test('a truncated recurring title still shows its hover tooltip', async ({ page }) => {
  await login(page)
  await page.goto('/budget/subscriptions')
  const title = page.getByRole('main').locator('.astryx-item').filter({ hasText: 'Netflix' })
    .locator('.astryx-text').filter({ hasText: /^Netflix$/ }).first()
  await expect(title).toBeVisible()
  await title.scrollIntoViewIfNeeded()
  await truncateTitle(title)
  await hoverTooltip(page, title, 'Netflix')
})

test('a clickable row label receives the pointer, so a truncated title can show its tooltip', async ({ page }) => {
  await login(page)
  await page.goto('/accounts')
  await expect(page.getByRole('main').getByRole('heading', { name: 'Comptes courants', level: 2 })).toBeVisible()
  const row = page.getByRole('main').locator('.astryx-item').filter({ hasText: 'Compte Courant BNP' }).first()
  const label = row.locator('span').filter({ hasText: /^Compte Courant BNP$/ }).last()
  await expect(label).toBeVisible()
  await label.scrollIntoViewIfNeeded()
  await expect.poll(() => pointerTarget(label)).toEqual({ self: true, owner: false })
})

test('dragging a recurring row title selects its text', async ({ page }) => {
  await login(page)
  await page.goto('/budget/subscriptions')
  const title = page.getByRole('main').locator('.astryx-item').filter({ hasText: 'Netflix' })
    .locator('.astryx-text').filter({ hasText: /^Netflix$/ }).first()
  await expect(title).toBeVisible()
  await title.scrollIntoViewIfNeeded()
  await expect.poll(() => dragSelect(page, title)).toContain('Netflix')
})

test('a clickable row label stays selectable, though Chromium may treat a drag on the inner link as a link drag', async ({ page }) => {
  await login(page)
  await page.goto('/settings')
  const label = page.getByRole('main').locator('.astryx-item').filter({ hasText: 'Apparence' })
    .getByText('Apparence').first()
  await expect(label).toBeVisible()
  // The stretched hit area used to take the drag. The label is reachable now; Chromium still
  // starts a link drag from a mouse press on the inner <a>, so a drag may select nothing.
  await dragSelect(page, label)
  await label.selectText()
  await expect.poll(() => page.evaluate(() => window.getSelection()?.toString() ?? '')).toBe('Apparence')
})

test('a click on an account row amount still opens the account', async ({ page }) => {
  await login(page)
  await page.goto('/accounts')
  await expect(page.getByRole('main').getByRole('heading', { name: 'Comptes courants', level: 2 })).toBeVisible()
  const row = page.getByRole('main').locator('.astryx-item').filter({ hasText: 'Compte Courant BNP' }).first()
  const amount = row.getByText(/2\s*340,20/).first()
  await expect(amount).toBeVisible()
  await amount.scrollIntoViewIfNeeded()
  const box = await amount.boundingBox()
  if (!box) throw new Error('the amount has no box')
  // The figure stays under the stretched hit area, so Playwright's locator click would
  // wait for the amount itself to receive the pointer. A coordinate click is the user's click.
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
  await expect(page).toHaveURL(/\/accounts\/\d+/)
})

test('a nested row menu still opens', async ({ page }) => {
  await login(page)
  await page.goto('/budget/subscriptions')
  const menu = page.getByRole('button', { name: 'Actions pour Netflix' })
  await expect(menu).toBeVisible()
  await menu.click()
  await expect(page.getByRole('menuitem', { name: 'Modifier' })).toBeVisible()
})

test('a visibility switch still toggles', async ({ page }) => {
  await login(page)
  await page.goto('/sync?tab=visibility')
  const toggle = page.getByRole('switch').first()
  await expect(toggle).toBeVisible()
  const before = await toggle.isChecked()
  await toggle.click()
  await expect(toggle).toBeChecked({ checked: !before })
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
