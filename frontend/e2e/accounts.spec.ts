import { test, expect } from '@playwright/test'
import { login } from './helpers'

test.describe('Accounts page', () => {
  test.beforeEach(async ({ page }) => {
    await login(page)
    await page.getByRole('link', { name: 'Comptes' }).click()
    await page.waitForURL('**/accounts')
  })

  test('lists the accounts by type', async ({ page }) => {
    await expect(page.getByRole('main').getByRole('heading', { name: 'Comptes courants', level: 2 })).toBeVisible()
  })

  test('should filter accounts by type', async ({ page }) => {
    const main = page.getByRole('main')
    await main.getByRole('tab', { name: 'Actions et fonds' }).click()
    await expect(main.getByRole('tab', { name: 'Actions et fonds' })).toHaveAttribute('aria-selected', 'true')
    // One type: its total, and no family headings over a single list.
    await expect(main.getByRole('tabpanel').getByText('Total', { exact: true })).toBeVisible()
    await expect(main.getByRole('heading', { level: 2 })).toHaveCount(0)

    // The period control also offers "Tout": the type tab is the one with the tab role.
    await main.getByRole('tab', { name: 'Tout', exact: true }).click()
    await expect(main.getByRole('heading', { name: 'Comptes courants', level: 2 })).toBeVisible()
  })

  test('should open add account dialog', async ({ page }) => {
    await page.getByRole('button', { name: 'Ajouter un compte' }).click()
    // Dialog should appear with the source choices
    await expect(page.getByRole('dialog')).toBeVisible()
    // Close via the dialog's close (X) button
    await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click()
    await expect(page.getByRole('dialog')).not.toBeVisible()
  })
})
