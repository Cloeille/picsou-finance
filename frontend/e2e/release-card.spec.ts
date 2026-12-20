import { test, expect, type Page } from '@playwright/test'
import { setupLocale } from './helpers'

// The release card's close button stays out of sight on a resting card, and shows whenever
// someone can reach it: on hover, while keyboard focus is in the card, and always on a touch
// screen, which has no hover. jsdom does not compute :hover or media queries, so this runs here.

test.use({ viewport: { width: 1440, height: 900 } })

const card = (page: Page) => page.getByRole('button', { name: /Nouveautés/ })
const close = (page: Page) => page.getByRole('button', { name: /Masquer jusqu.à la prochaine version/ })
/** The opacity of the layer that shows or hides the close button, once its fade has settled. */
const closeOpacity = (page: Page) => close(page).evaluate(async (button) => {
  const layer = button.closest('.picsou-hover-reveal')
  if (!layer) throw new Error('the close button lost its reveal layer')
  await Promise.all(layer.getAnimations().map((animation) => animation.finished))
  return Number(getComputedStyle(layer).opacity)
})

async function open(page: Page) {
  await setupLocale(page)
  await page.goto('/')
  await expect(card(page)).toBeVisible()
}

test('the close button shows on hover and on keyboard focus, not on a resting card', async ({ page }) => {
  await open(page)
  expect(await closeOpacity(page)).toBe(0)

  await card(page).hover()
  expect(await closeOpacity(page)).toBe(1)

  await page.mouse.move(1000, 450)
  expect(await closeOpacity(page)).toBe(0)

  // Keyboard focus on the card, then on the close button itself, keeps it in sight.
  await card(page).focus()
  expect(await closeOpacity(page)).toBe(1)
  await page.keyboard.press('Tab')
  await expect(close(page)).toBeFocused()
  expect(await closeOpacity(page)).toBe(1)
})

test.describe('on a touch screen', () => {
  // A touch device, not a CDP media override: this Chromium ignores an emulated `hover` feature,
  // while touch emulation makes `(hover: none)` match as on a phone or tablet.
  test.use({ hasTouch: true, isMobile: true })

  test('the close button is always shown', async ({ page }) => {
    await open(page)
    expect(await closeOpacity(page)).toBe(1)
  })
})

test('closing the card keeps it closed on the next visit', async ({ page }) => {
  await open(page)
  await card(page).hover()
  await close(page).click()
  await expect(card(page)).toHaveCount(0)

  // A fresh page of the same browser: setupLocale's init script would rewrite the stored state
  // on a reload of this one.
  const again = await page.context().newPage()
  await again.goto('/')
  await expect(again.getByRole('button', { name: 'Mon compte' })).toBeVisible()
  await expect(card(again)).toHaveCount(0)
})
