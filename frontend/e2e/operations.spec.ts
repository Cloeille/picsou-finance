import { test, expect, type Page } from '@playwright/test'
import { login } from './helpers'

// The Budget's Operations tab, on the demo data. The unit tests cover what is sent; these cover
// what jsdom cannot: the popover and the bottom sheet the browser draws, and the notification.

async function openOperations(page: Page) {
  await login(page)
  await page.goto('/budget/transactions')
  // A table from a tablet up, a list of buttons on a phone: both name the merchant.
  await expect(page.getByRole('main').getByRole('button', { name: /Amazon/ }).first()).toBeVisible()
}

test.describe('Operations', () => {
  test.use({ viewport: { width: 1280, height: 900 } })

  test('files an operation from its row and puts it back with Undo', async ({ page }) => {
    await openOperations(page)
    const category = page.getByRole('main').getByRole('row').filter({ hasText: 'Amazon' })
      .getByRole('button', { name: /Catégorie pour Amazon/ })
    await expect(category).toContainText('À classer')

    await category.click()
    await page.getByRole('option', { name: 'Courses', exact: true }).click()
    await expect(category).toContainText('Courses')

    await page.getByRole('button', { name: 'Annuler' }).click()
    await expect(category).toContainText('À classer')
  })

  test('totals the ticked rows', async ({ page }) => {
    await openOperations(page)
    const rows = page.getByRole('main').getByRole('row')
    await rows.filter({ hasText: 'Amazon' }).getByRole('checkbox').check()
    await rows.filter({ hasText: 'Netflix' }).getByRole('checkbox').check()

    const bulk = page.getByRole('group', { name: 'Actions sur la sélection' })
    await expect(bulk).toContainText('2 sélectionnées')
    await expect(bulk).toContainText('-61,40')

    // The ticks and the amounts line up with the text of the card, as everywhere else.
    const card = (await page.getByText(/^\d+ sélectionnées?$/).boundingBox())!
    const tick = (await rows.filter({ hasText: 'Amazon' }).getByRole('checkbox').boundingBox())!
    expect(Math.abs(tick.x - card.x)).toBeLessThanOrEqual(1)
  })
})

test.describe('Operations on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true })

  test('lists the rows, opens the filters and a choice as sheets, and a row as its details', async ({ page }) => {
    await openOperations(page)
    const main = page.getByRole('main')

    // On a phone the account and category filters wait behind one button, in a sheet of their own.
    await main.getByRole('button', { name: 'Filtres', exact: true }).click()
    const filters = page.getByRole('dialog', { name: 'Filtres' })
    await filters.getByRole('button', { name: /Toutes les catégories/ }).click()
    const option = page.getByRole('option', { name: 'Courses', exact: true })
    await expect(option).toBeVisible()
    // A sheet rises from the bottom of the screen rather than hanging under the field.
    const box = await option.boundingBox()
    expect(box!.y).toBeGreaterThan(844 / 2)
    await page.keyboard.press('Escape')
    await filters.getByRole('button', { name: 'Voir les opérations' }).click()
    await expect(filters).toBeHidden()

    await main.getByRole('button', { name: /Amazon/ }).first().click()
    await expect(page.getByRole('dialog')).toContainText('Amazon')
  })
})

// The operations still to classify: one choice files a row, the notice undoes it or makes a rule.
test.describe('Operations to classify', () => {
  test.use({ viewport: { width: 1280, height: 900 } })

  test('files a row with one choice and brings it back with Undo', async ({ page }) => {
    await login(page)
    await page.goto('/budget/transactions?show=toReview')
    const main = page.getByRole('main')
    const sncf = main.locator('li', { hasText: 'SNCF' })

    await sncf.getByRole('button', { name: /Catégorie pour SNCF/ }).click()
    await page.getByRole('option', { name: 'Transport', exact: true }).click()
    await expect(sncf).toHaveCount(0)

    const notice = page.locator('[data-sonner-toast]').filter({ hasText: 'SNCF classée dans Transport' })
    await expect(notice.getByRole('button', { name: 'Créer une règle' })).toBeVisible()
    await notice.getByRole('button', { name: 'Annuler' }).click()
    await expect(sncf).toHaveCount(1)
  })

  test('learns a rule from the notice and files the other operations kept in its preview', async ({ page }) => {
    await login(page)
    await page.goto('/budget/transactions?show=toReview')
    const main = page.getByRole('main')
    const sncf = main.locator('li', { hasText: 'SNCF' })
    await sncf.getByRole('button', { name: /Catégorie pour SNCF/ }).click()
    await page.getByRole('option', { name: 'Transport', exact: true }).click()
    await page.locator('[data-sonner-toast]').getByRole('button', { name: 'Créer une règle' }).click()

    const dialog = page.getByRole('dialog', { name: 'Créer une règle' })
    await expect(dialog.getByRole('button', { name: 'SNCF', pressed: true })).toBeVisible()
    await expect(dialog.getByText(/autres opérations correspondent/)).toBeVisible()
    const rows = dialog.getByRole('checkbox')
    await expect(rows.first()).toBeChecked()
    // The list scrolls inside the dialog: its actions stay in view whatever its length.
    await expect(dialog.getByRole('button', { name: 'Créer la règle' })).toBeInViewport()

    await rows.first().uncheck()
    await dialog.getByRole('button', { name: 'Créer la règle' }).click()
    await expect(dialog).toBeHidden()
    await expect(page.locator('[data-sonner-toast]').filter({ hasText: 'Règle créée' })).toBeVisible()
  })
})
