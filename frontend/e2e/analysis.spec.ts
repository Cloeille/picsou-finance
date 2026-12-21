import { test, expect } from '@playwright/test'
import { login } from './helpers'

test.describe('Analysis', () => {
  test.beforeEach(async ({ page }) => {
    await login(page)
  })

  test('should navigate to Analyse from the sidebar', async ({ page }) => {
    await page.getByRole('link', { name: 'Analyse' }).click()
    await page.waitForURL('**/analysis')
    await expect(page.getByRole('heading', { name: 'Analyse' })).toBeVisible()
  })

  test('should explain the score and show every tier', async ({ page }) => {
    await page.goto('/analysis')
    const balance = page.getByRole('tabpanel', { name: 'Équilibre' })
    // The note is a row of the score table, its parts the rows under it; how it is computed is
    // behind the icon beside it.
    await expect(balance.locator('[data-fact="score"]')).toContainText(/Note.*\d+ sur 100/)
    await expect(balance.locator('[data-fact="safetyNet"]')).toBeVisible()
    await expect(balance.locator('[data-fact="allocation"]')).toBeVisible()
    await balance.getByRole('button', { name: 'Comment la note est calculée' }).hover()
    await expect(page.getByRole('tooltip')).toContainText(/compte pour 40\s%/)
    // The cushion is measured in euros beside the allocation bars, not as one of them.
    await expect(balance.getByText("Répartition par classe d'actifs")).toBeVisible()
    for (const tier of ['Immobilier', 'Actions et ETF', 'Crypto', 'Actifs alternatifs']) {
      await expect(balance.getByText(tier, { exact: true })).toBeVisible()
    }
  })

  test('should open the targets dialog and offer the estimate', async ({ page }) => {
    await page.goto('/analysis')
    await page.getByRole('button', { name: 'Mes cibles' }).click()
    await expect(page.getByText("Mes cibles d'allocation")).toBeVisible()
    await expect(page.getByLabel('Dépenses mensuelles obligatoires')).toBeVisible()
    // Only one suggestion is offered: the transaction-derived estimate wins over recurring series.
    await expect(page.getByText(/Estimé à/)).toBeVisible()
    await expect(page.getByText(/D'après vos récurrents/)).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Utiliser' })).toHaveCount(1)
  })

  test('should refuse targets that do not add up to 100%', async ({ page }) => {
    await page.goto('/analysis')
    await page.getByRole('button', { name: 'Mes cibles' }).click()
    // In the dialog: the allocation chart behind it names its slices too.
    const dialog = page.getByRole('dialog')
    await dialog.getByLabel('Crypto (%)').fill('40')
    // Never greyed out: the total says what is over, and a press leaves the dialog open.
    await expect(dialog.getByText(/de trop/)).toBeVisible()
    await dialog.getByRole('button', { name: 'Enregistrer' }).click()
    await expect(dialog).toBeVisible()
  })

  test('should show the sector and geographic breakdowns', async ({ page }) => {
    await page.goto('/analysis')
    await page.getByRole('tab', { name: 'Diversification' }).click()
    // Each breakdown is a section named by its heading; the same words also name the tabs of the
    // unclassified positions, so a bare text lookup would match those too.
    const sectors = page.getByRole('region', { name: 'Secteurs' })
    const zones = page.getByRole('region', { name: 'Zones géographiques' })
    await expect(sectors).toBeVisible()
    await expect(zones).toBeVisible()
    // Keys resolved through the labels the holding modal already ships.
    await expect(sectors.getByText('Technologie', { exact: true })).toBeVisible()
    await expect(zones.getByText('États-Unis', { exact: true })).toBeVisible()
  })

  test('should state what the breakdown could not classify', async ({ page }) => {
    await page.goto('/analysis')
    await page.getByRole('tab', { name: 'Diversification' }).click()
    // Coverage is stated rather than renormalised away — a bar over part of the portfolio must
    // not read as one over all of it. The figure is a row; what it covers, behind its icon.
    await expect(page.locator('[data-fact="coverage"]')).toContainText(/Couverture.*\d+\s%/)
    await page.locator('[data-fact="coverage"]').getByRole('button').hover()
    await expect(page.getByRole('tooltip')).toContainText(/Cette répartition couvre \d+\s% de vos actions et ETF/)
    // The unplaced amount opens from its axis, not a third time from the summary above.
    await expect(page.getByRole('button', { name: 'Voir le détail du montant non classé', exact: true })).toHaveCount(0)
    const axisBadge = page.getByRole('button', {
      name: 'Voir le détail du montant non classé pour Zones géographiques',
      exact: true,
    })
    await expect(axisBadge).toBeVisible()
    await axisBadge.click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByText('Positions non classées')).toBeVisible()
    await expect(dialog.getByText('Actions Monde (FCPE)')).toBeVisible()
    await expect(dialog.getByText('Pas de profil (non encore recherché)')).toBeVisible()
    await expect(dialog.getByRole('button', { name: /Classer/ }).first()).toBeVisible()
    await dialog.getByRole('tab', { name: /Secteurs/ }).click()
    await expect(dialog.getByText('Amundi Private Assets ETF')).toBeVisible()
    await expect(dialog.getByText('Composition incomplète')).toBeVisible()
    await expect(
      dialog.getByText("Composition publiée partielle : le reste n'est pas connu"),
    ).toBeVisible()
    // Only FCPE-DEMO (NO_PROFILE) gets a Classify button; INCOMPLETE_COMPOSITION never does.
    await expect(dialog.getByRole('button', { name: /Classer/ })).toHaveCount(1)
  })
})
