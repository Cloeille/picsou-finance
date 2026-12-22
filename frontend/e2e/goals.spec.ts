import { test, expect } from '@playwright/test'
import { login } from './helpers'

test.describe('Goals page', () => {
  test.beforeEach(async ({ page }) => {
    await login(page)
    await page.getByRole('link', { name: 'Objectifs' }).click()
    await page.waitForURL('**/goals')
  })

  test('should show demo savings goal cards with progress bars and their state in words', async ({ page }) => {
    for (const name of ['Voyage au Japon', 'Apport immobilier', 'Nouvelle voiture']) {
      const card = page.getByRole('listitem').filter({ has: page.getByRole('link', { name }) })
      await expect(card).toBeVisible()
      await expect(card.getByRole('progressbar')).toBeVisible()
      await expect(card.getByText(/^(Dans les temps|En retard|Atteint)$/)).toBeVisible()
      // What to put aside a month until the deadline is a row, its amount at the end.
      const monthly = card.locator('[data-fact="monthly"]')
      await expect(monthly).toContainText(/^Par mois jusqu'en /)
      await expect(monthly.locator('dd')).toHaveText(/\d.*€/)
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

  test('should list scheduled investments in their own section', async ({ page }) => {
    await expect(page.getByRole('heading', { name: 'Versements programmés' })).toBeVisible()
    // A scheduled investment has no target, so it leads with its monthly amount, not a percentage.
    const card = page.getByRole('listitem').filter({ hasText: 'Versement mensuel PEA' })
    await expect(card.getByText('par mois', { exact: true })).toBeVisible()
    await expect(card.getByRole('progressbar')).toHaveCount(0)
  })

  test('should switch the create dialog between the two goal shapes', async ({ page }) => {
    await page.getByRole('button', { name: 'Nouvel objectif' }).click()
    await expect(page.getByLabel('Montant cible')).toBeVisible()

    await page.getByRole('radio', { name: /Versement programmé/ }).check()
    // The target machinery is replaced, not merely hidden alongside.
    await expect(page.getByLabel('Montant mensuel')).toBeVisible()
    await expect(page.getByLabel('Montant cible')).toHaveCount(0)
  })

  test('should reveal a plan position breakdown from its card', async ({ page }) => {
    const card = page.getByRole('listitem').filter({ hasText: 'Versement mensuel PEA' })
    // Collapsed by default: the split is detail, the monthly amount is the headline.
    await expect(page.getByText('Non alloué')).toBeHidden()

    await card.getByRole('button', { name: 'Détail des positions' }).click()

    await expect(page.getByText('AAPL')).toBeVisible()
    // The demo plan splits 250 of its 300, so the remainder has to be stated.
    await expect(page.getByText('Non alloué')).toBeVisible()
  })

  test('should split a monthly amount across positions the account already holds', async ({ page }) => {
    await page.getByRole('button', { name: 'Nouvel objectif' }).click()
    // The demo plan's card behind the dialog carries the same account name as a badge.
    const dialog = page.getByRole('dialog')
    await dialog.getByRole('radio', { name: /Versement programmé/ }).check()
    await dialog.getByLabel('Montant mensuel', { exact: true }).fill('400')

    // No account picked yet, so there is nothing legitimate to split across.
    await expect(dialog.getByText("Choisissez d'abord le compte alimenté.")).toBeVisible()

    // One account per plan: picked from a list, not ticked among boxes.
    await dialog.getByRole('combobox', { name: /Compte alimenté/ }).click()
    await page.getByRole('option', { name: /PEA BoursoBank/ }).click()
    await dialog.getByText('AAPL', { exact: true }).click()
    await dialog.getByLabel('Montant mensuel sur AAPL').fill('500')

    // Over the plan's own amount: refused here, before the 422 has to say it.
    await expect(dialog.getByText(/^500\s€ répartis, soit 100\s€ de plus que le montant mensuel\.$/)).toBeVisible()
    // Never greyed out: a press saves nothing and the dialog stays on the split.
    await dialog.getByRole('button', { name: 'Enregistrer' }).click()
    await expect(dialog).toBeVisible()

    await dialog.getByLabel('Montant mensuel sur AAPL').fill('250')
    await expect(dialog.getByText(/^250\s€ répartis, il reste 150\s€\.$/)).toBeVisible()
  })

  test('should compare the savings rate against the French average', async ({ page }) => {
    await expect(page.getByText(/^Vous versez 300\s€ par mois, soit 11[.,]0\s%\sde vos revenus nets\./)).toBeVisible()
    // The benchmark is indicative only, so it is quoted in a tooltip rather than as a verdict.
    await page.getByRole('button', { name: 'À propos de la moyenne française' }).hover()
    await expect(page.getByRole('tooltip')).toContainText(/ménages en France.*17[.,]5\s%/)
  })
})

test.describe('Goal months on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 } })

  test('should open the months on the month in progress and correct one in a dialog', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-10-15T12:00:00'))
    await login(page)
    await page.goto('/goals/2/calendar')

    // The old calendar address lands on the goal's page, at its months.
    await expect(page.getByRole('heading', { name: 'Mois par mois' })).toBeFocused()

    // Demo goal 2 started eleven months before the frozen date and runs years ahead: the row
    // scrolls sideways and opens on October 2026, not on November 2025.
    const months = page.getByRole('group', { name: 'Ce qui a été mis de côté chaque mois' })
    const current = months.getByRole('button', { name: 'Octobre 2026' })
    await expect(current).toHaveAttribute('aria-current', 'date')
    await expect(current).toBeInViewport({ ratio: 1 })
    await expect(months.getByRole('button', { name: 'Novembre 2025' })).not.toBeInViewport()

    await months.getByRole('button', { name: 'Septembre 2026' }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByRole('heading', { name: 'Septembre 2026' })).toBeVisible()
    await expect(dialog.getByRole('textbox', { name: 'Mis de côté' })).toBeVisible()
    await expect(dialog.getByRole('textbox', { name: 'Objectif du mois' })).toBeVisible()
    const box = (await dialog.boundingBox())!
    expect(box.x).toBeGreaterThanOrEqual(0)
    expect(box.x + box.width).toBeLessThanOrEqual(390)
  })
})
