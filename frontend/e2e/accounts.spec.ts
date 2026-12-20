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
    // One type: its total, and no family headings over a single list. Other level-2 headings
    // stay (the positions card of an investment type loads in after the list).
    await expect(main.getByRole('tabpanel').getByText('Total', { exact: true })).toBeVisible()
    await expect(main.getByRole('heading', { level: 2, name: /^(Actions et fonds|Comptes courants)$/ })).toHaveCount(0)

    // The period control also offers "Tout": the type tab is the one with the tab role.
    await main.getByRole('tab', { name: 'Tout', exact: true }).click()
    await expect(main.getByRole('heading', { name: 'Comptes courants', level: 2 })).toBeVisible()
  })

  test('should open add account dialog', async ({ page }) => {
    await page.getByRole('button', { name: 'Ajouter un compte' }).click()
    // Dialog should appear with the source choices
    await expect(page.getByRole('dialog')).toBeVisible()
    // Close via the dialog's close (X) button
    await page.getByRole('dialog').getByRole('button', { name: 'Fermer' }).click()
    await expect(page.getByRole('dialog')).not.toBeVisible()
  })

  test("a position's classification opens centred over its details, which stay open", async ({ page }) => {
    await page.goto('/accounts/2')
    await page.getByRole('main').getByText('NVIDIA Corp.', { exact: true }).click()
    const details = page.getByRole('dialog', { name: 'NVIDIA Corp.' })
    await expect(details).toBeVisible()

    await details.getByRole('button', { name: 'Avancé' }).click()
    await details.getByRole('button', { name: 'Classer' }).click()
    const classify = page.getByRole('dialog', { name: 'Classer ce titre' })
    await expect(classify).toBeVisible()
    await expect(details).toBeVisible()

    // The account page lays its children out with `space-y-*`; a modal is one of them in the
    // DOM, and that spacing once took its auto margins, pinning it to the top of the screen.
    // Measured once the opening animation has settled.
    await expect.poll(async () => {
      const box = await classify.boundingBox()
      const viewport = page.viewportSize()
      if (!box || !viewport) return Infinity
      return Math.round(Math.abs(box.y - (viewport.height - box.height) / 2))
    }).toBeLessThanOrEqual(1)

    await classify.getByRole('button', { name: 'Annuler' }).click()
    await expect(classify).toBeHidden()
    await expect(details).toBeVisible()
  })
})
