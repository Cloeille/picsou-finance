import { expect, test, type Page } from '@playwright/test'
import { setupLocale } from '../e2e/helpers'

const member = { username: 'jane', role: 'ADMIN', memberId: 1, displayName: 'Jane' }
const setup = { state: 'COMPLETE', needsSetup: false, integrations: {}, referenceCurrency: 'EUR' }

/**
 * Opens the shipped bundle on `/`. No backend runs: only what the app asks before its first page is
 * answered here, the rest is a 404 that a page must survive. Returns the errors the browser raises.
 */
async function open(page: Page, session: typeof member | null) {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  await setupLocale(page)
  await page.route(/\/(api|actuator)\//, (route) => {
    const { pathname } = new URL(route.request().url())
    if (pathname === '/actuator/health') return route.fulfill({ json: { status: 'UP' } })
    if (pathname === '/api/setup/status') return route.fulfill({ json: setup })
    if (pathname === '/api/auth/refresh') {
      return session ? route.fulfill({ json: session }) : route.fulfill({ status: 401, json: {} })
    }
    return route.fulfill({ status: 404, json: {} })
  })
  await page.goto('/')
  return errors
}

test('a visitor without a session gets the sign-in form', async ({ page }) => {
  const errors = await open(page, null)

  await expect(page.locator('input[autocomplete="current-password"]')).toBeVisible({ timeout: 15_000 })
  await expect(page).toHaveURL(/\/login/)

  expect(errors).toEqual([])
})

test('a member gets the dashboard, then a page of its own chunk', async ({ page }) => {
  const errors = await open(page, member)

  await expect(page.getByRole('heading', { level: 1, name: 'Accueil' })).toBeVisible({ timeout: 15_000 })
  await page.getByRole('link', { name: 'Objectifs' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Objectifs' })).toBeVisible()

  expect(errors).toEqual([])
})
