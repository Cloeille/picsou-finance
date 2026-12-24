import { expect, test } from '@playwright/test'
import { login } from '../e2e/helpers'

test('the production build starts, then loads a page of its own chunk', async ({ page }) => {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))

  await login(page)
  await expect(page.getByText('Patrimoine net').first()).toBeVisible({ timeout: 15_000 })
  await page.getByRole('link', { name: 'Objectifs' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Objectifs' })).toBeVisible()

  expect(errors).toEqual([])
})
