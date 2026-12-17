import { test, expect } from '@playwright/test'
import { login } from './helpers'
import { Buffer } from 'node:buffer'

test.describe('Connections page', () => {
  test.beforeEach(async ({ page }) => {
    await login(page)
    await page.goto('/sync')
    await page.waitForURL('**/sync')
  })

  test('should list every supported provider as a link to its page', async ({ page }) => {
    const providerNames = [
      'Banques européennes',
      'Plateformes crypto',
      'Portefeuilles crypto',
      'Trade Republic',
      'Revolut',
      'BoursoBank',
      "Caisse d'Epargne",
      'La Banque Postale',
      'BNP Paribas / Hello bank!',
      'Banque Populaire',
      'Bourse Direct',
      'DEGIRO',
      'Interactive Brokers',
      'SimpleFIN',
      'Wise Jars',
      'Yomoni',
      'Amundi',
      'Crédit Mutuel / CIC Épargne Salariale',
      'Natixis Interépargne',
      'CIC / Crédit Mutuel (livrets)',
      'Fortuneo',
      'American Express',
      'CORUM',
      'Sofidy',
      'La Première Brique',
      'Louve Invest',
      'Actual Budget',
      'Finary',
      'Import HomeBank',
      'Comptes affichés',
    ]

    const rows = page.getByRole('main').getByRole('listitem').getByRole('link')
    for (const name of providerNames) {
      await expect(rows.filter({ hasText: name }).getByText(name, { exact: true })).toBeVisible()
    }
    await expect(rows).toHaveCount(providerNames.length)
  })

  test('should require a currency for QIF files and reset it for HomeBank backups', async ({ page }) => {
    await page.getByRole('link', { name: 'Import HomeBank', exact: true }).click()
    const fileInput = page.getByLabel('Fichier HomeBank')
    const qif = Buffer.from('!Account\nNSynthetic Checking\nTBank\n^\n!Type:Bank\nD2024/01/01\nT-12.34\nPTest transaction\n^\n')
    await fileInput.setInputFiles({
      name: 'sample.qif',
      mimeType: 'text/plain',
      buffer: qif,
    })

    const previewButton = page.getByRole('button', { name: "Prévisualiser l'import" })
    const currencyInput = page.getByLabel('Devise du QIF (ISO 4217)')
    await expect(currencyInput).toBeVisible()
    await expect(page.getByLabel('Mot de passe du fichier (si nécessaire)')).toHaveCount(0)
    await expect(previewButton).toBeDisabled()

    await currencyInput.fill('ABC')
    await expect(previewButton).toBeDisabled()
    await currencyInput.fill('EUR')
    await expect(previewButton).toBeEnabled()

    await fileInput.setInputFiles({
      name: 'sample.hbexport',
      mimeType: 'application/octet-stream',
      buffer: Buffer.from('synthetic HomeBank backup fixture'),
    })
    await expect(page.getByLabel('Mot de passe du fichier (si nécessaire)')).toBeVisible()
    await expect(page.getByLabel('Devise du QIF (ISO 4217)')).toHaveCount(0)

    await fileInput.setInputFiles({
      name: 'sample.qif',
      mimeType: 'text/plain',
      buffer: qif,
    })
    await expect(page.getByLabel('Devise du QIF (ISO 4217)')).toHaveValue('')
    await expect(page.getByLabel('Mot de passe du fichier (si nécessaire)')).toHaveCount(0)
  })

  test('should show the disconnected Fortuneo panel without a contract error', async ({ page }) => {
    await page.getByRole('link', { name: 'Fortuneo', exact: true }).click()

    await expect(page.getByText('Aucune session active')).toBeVisible()
    await expect(page.getByLabel('Identifiant')).toBeVisible()
    await expect(page.getByText(/Invalid input|syncStatus|ZodError/)).toHaveCount(0)
  })

  test('should open the La Banque Postale page and show its identifier form', async ({ page }) => {
    await page.getByRole('link', { name: 'La Banque Postale', exact: true }).click()

    await expect(page.locator('#lbp-customer-id')).toBeVisible()
    await expect(page.getByLabel('Identifiant', { exact: true })).toBeVisible()
    await expect(page.getByText('Aucune session active')).toBeVisible()
  })

  // Each connector is a page of its own: its address names it, and Back returns to the list.
  test('should open the Exchanges page and come back to the list', async ({ page }) => {
    await page.getByRole('link', { name: 'Plateformes crypto' }).click()
    await page.waitForURL('**/sync?tab=exchanges')
    await expect(page.getByText('Ajouter une plateforme')).toBeVisible()
    await page.getByRole('main').getByRole('link', { name: 'Retour' }).click()
    await page.waitForURL(/\/sync$/)
    await expect(page.getByRole('heading', { level: 1, name: 'Connexions' })).toBeVisible()
  })

  test('should open the Wallets page', async ({ page }) => {
    await page.getByRole('link', { name: 'Portefeuilles crypto' }).click()
    await expect(page.getByText('Ajouter un portefeuille')).toBeVisible()
  })

  test('should open the Finary page and show login + file import', async ({ page }) => {
    await page.getByRole('link', { name: 'Finary' }).click()
    // API-login form should be visible
    await expect(page.getByText('Se connecter à Finary')).toBeVisible()
    // Upload area should be visible
    await expect(page.getByText('Importer un fichier Finary (.xlsx)').first()).toBeVisible()
  })

  test('should open the Actual Budget page and show the file import', async ({ page }) => {
    await page.getByRole('link', { name: 'Actual Budget', exact: true }).click()
    await expect(page.getByText('Importer un export Actual Budget')).toBeVisible()
    await expect(page.getByRole('button', { name: "Prévisualiser l'import" })).toBeDisabled()
  })

  test('should open a connector directly via the ?tab= query param', async ({ page }) => {
    await page.goto('/sync?tab=exchanges')
    await expect(page.getByText('Ajouter une plateforme')).toBeVisible()
  })
})
