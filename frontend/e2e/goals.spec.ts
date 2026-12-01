import { test, expect } from '@playwright/test'
import { login } from './helpers'

test.describe('Goals page', () => {
  test.beforeEach(async ({ page }) => {
    await login(page)
    await page.getByRole('link', { name: 'Objectifs' }).click()
    await page.waitForURL('**/goals')
  })

  test('should show demo savings goal cards with progress bars', async ({ page }) => {
    for (const name of ['Voyage au Japon', 'Apport immobilier', 'Nouvelle voiture']) {
      const card = page.locator('[data-slot="card"]').filter({ hasText: name })
      await expect(card).toBeVisible()
      await expect(card.getByRole('progressbar')).toBeVisible()
    }
  })

  test('should open add goal dialog', async ({ page }) => {
    await page.getByRole('button', { name: 'Nouvel objectif' }).click()
    // Dialog should appear with form fields
    await expect(page.getByRole('dialog')).toBeVisible()
    await expect(page.getByLabel('Montant cible')).toBeVisible()
    // Close dialog
    await page.getByRole('button', { name: 'Annuler' }).click()
    await expect(page.getByRole('dialog')).not.toBeVisible()
  })

  test('should list recurring investment plans in their own section', async ({ page }) => {
    await expect(page.getByText('Investissements récurrents')).toBeVisible()
    await expect(page.getByText('DCA mensuel PEA')).toBeVisible()
    // A recurring plan has no target, so it leads with its monthly amount, not a percentage.
    const card = page.locator('[data-slot="card"]').filter({ hasText: 'DCA mensuel PEA' })
    await expect(card.getByText('/ mois')).toBeVisible()
    await expect(card.getByText(/% atteint/)).toHaveCount(0)
  })

  test('should switch the create dialog between the two goal shapes', async ({ page }) => {
    await page.getByRole('button', { name: 'Nouvel objectif' }).click()
    await expect(page.getByLabel('Montant cible')).toBeVisible()

    await page.getByRole('button', { name: 'Investissement mensuel' }).click()
    // The target machinery is replaced, not merely hidden alongside.
    await expect(page.getByLabel('Montant mensuel')).toBeVisible()
    await expect(page.getByLabel('Montant cible')).toHaveCount(0)
  })

  test('should reveal a plan position breakdown from its card', async ({ page }) => {
    const card = page.locator('[data-slot="card"]').filter({ hasText: 'DCA mensuel PEA' })
    // Collapsed by default: the split is detail, the monthly amount is the headline.
    await expect(page.getByText('Non alloué')).toHaveCount(0)

    await card.getByRole('button', { name: 'Afficher le détail des positions' }).click()

    await expect(page.getByText('AAPL')).toBeVisible()
    // The demo plan splits 250 of its 300, so the remainder has to be stated.
    await expect(page.getByText('Non alloué')).toBeVisible()
  })

  test('should split a monthly amount across positions the account already holds', async ({ page }) => {
    await page.getByRole('button', { name: 'Nouvel objectif' }).click()
    // The demo plan's card behind the dialog carries the same account name as a badge.
    const dialog = page.getByRole('dialog')
    await dialog.getByRole('button', { name: 'Investissement mensuel' }).click()
    await dialog.getByLabel('Montant mensuel').fill('400')

    // No account picked yet, so there is nothing legitimate to split across.
    await expect(dialog.getByText("Choisissez d'abord le compte alimenté.")).toBeVisible()

    await dialog.getByText('PEA BoursoBank').click()
    await dialog.getByText('AAPL').click()
    await dialog.getByLabel('Montant mensuel sur AAPL').fill('500')

    // Over the plan's own amount: refused here, before the 422 has to say it.
    await expect(dialog.getByRole('button', { name: 'Enregistrer' })).toBeDisabled()

    await dialog.getByLabel('Montant mensuel sur AAPL').fill('250')
    await expect(dialog.getByRole('button', { name: 'Enregistrer' })).toBeEnabled()
  })

  test('should compare the savings rate against the French average', async ({ page }) => {
    await expect(page.getByText("Taux d'épargne")).toBeVisible()
    // The benchmark is indicative only, so it is quoted in a tooltip rather than as a verdict.
    await page.getByRole('button', { name: 'À propos de la moyenne française' }).hover()
    await expect(page.getByRole('tooltip')).toContainText(/ménages en France.*17[.,]5\s%/)
  })
})

test.describe('Goal calendar on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 } })

  test('should wrap the months instead of running them off the screen', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-10-15T12:00:00'))
    await login(page)
    await page.goto('/goals/2/calendar')

    // 12 = Nov 2025 through Oct 2026: demo goal 2 is created 11 months before today (the frozen
    // date), and the current month is included. `:not([title])` skips the backfill button.
    const months = page.locator('[data-slot="card-content"] > .grid > button:not([title])')
    await expect(months).toHaveCount(12)

    // Horizontal containment only: a wrapping year is allowed to run below the fold.
    for (const box of await months.evaluateAll(els => els.map(el => el.getBoundingClientRect().toJSON()))) {
      expect(box.x).toBeGreaterThanOrEqual(0)
      expect(box.x + box.width).toBeLessThanOrEqual(390)
    }
  })
})
