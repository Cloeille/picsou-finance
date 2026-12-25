import { test, expect } from '@playwright/test'
import { login, setupLocale } from './helpers'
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
      'Société Générale',
      'Bourse Direct',
      'DEGIRO',
      'Interactive Brokers',
      'SimpleFIN',
      'Wise Jars',
      'Yomoni',
      'Amundi',
      'Crédit Mutuel / CIC Épargne Salariale',
      'Groupama Épargne Salariale',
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
    const currencyInput = page.getByLabel('Devise du compte')
    await expect(currencyInput).toBeVisible()
    await expect(page.getByLabel('Mot de passe du fichier')).toHaveCount(0)
    // Never greyed out: pressed without a valid currency, it says so under the field.
    // Within the page: Astryx also speaks the message through a hidden live region on <body>.
    const currencyMessage = page.getByRole('main').getByText('Saisissez un code de devise à trois lettres, comme EUR.')
    await previewButton.click()
    await expect(currencyMessage).toBeVisible()

    await currencyInput.fill('ABC')
    await previewButton.click()
    await expect(currencyMessage).toBeVisible()
    await currencyInput.fill('EUR')
    await expect(currencyMessage).toHaveCount(0)

    await fileInput.setInputFiles({
      name: 'sample.hbexport',
      mimeType: 'application/octet-stream',
      buffer: Buffer.from('synthetic HomeBank backup fixture'),
    })
    await expect(page.getByLabel('Mot de passe du fichier')).toBeVisible()
    await expect(page.getByLabel('Devise du compte')).toHaveCount(0)

    await fileInput.setInputFiles({
      name: 'sample.qif',
      mimeType: 'text/plain',
      buffer: qif,
    })
    await expect(page.getByLabel('Devise du compte')).toHaveValue('')
    await expect(page.getByLabel('Mot de passe du fichier')).toHaveCount(0)
  })

  test('should show the disconnected Fortuneo panel without a contract error', async ({ page }) => {
    await page.getByRole('link', { name: 'Fortuneo', exact: true }).click()

    // With no session the panel opens on its sign-in form, which says so: no "no session" line.
    await expect(page.getByLabel('Identifiant')).toBeVisible()
    await expect(page.getByText(/Invalid input|syncStatus|ZodError/)).toHaveCount(0)
  })

  test('should open the La Banque Postale page and show its identifier form', async ({ page }) => {
    await page.getByRole('link', { name: 'La Banque Postale', exact: true }).click()

    await expect(page.locator('#lbp-customer-id')).toBeVisible()
    await expect(page.getByLabel('Identifiant', { exact: true })).toBeVisible()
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
    // Never greyed out: pressed with no file, it says one is needed.
    await page.getByRole('button', { name: "Prévisualiser l'import" }).click()
    await expect(page.getByRole('main').getByText("Choisissez d'abord un fichier.")).toBeVisible()
  })

  test('should open a connector directly via the ?tab= query param', async ({ page }) => {
    await page.goto('/sync?tab=exchanges')
    await expect(page.getByText('Ajouter une plateforme')).toBeVisible()
  })
})

test('connects a Groupama PEE from Add account with a confirmation code', async ({ page }) => {
  await setupLocale(page)
  await page.goto('/accounts')
  await page.getByRole('button', { name: 'Ajouter un compte' }).click()
  const modal = page.getByRole('dialog')
  await modal.getByRole('searchbox').fill('groupama')
  await modal.getByRole('button', { name: /Groupama Épargne Salariale/ }).click()
  await expect(modal.getByText(/PEE.*lecture seule/)).toBeVisible()
  await modal.getByLabel('Numéro de client').fill('fixture')
  await modal.getByLabel('Mot de passe').fill('example')
  await modal.getByRole('button', { name: 'Se connecter' }).click()
  await modal.getByLabel('Code de confirmation').fill('001234')
  await modal.getByRole('button', { name: 'Valider le code' }).click()
  await expect(modal.getByRole('heading', { name: 'Vos comptes' })).toBeVisible()
  await modal.getByRole('button', { name: 'Terminer' }).click()
  await expect(modal).toBeHidden()
})
