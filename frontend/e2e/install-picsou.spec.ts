import { expect, test, type Page } from '@playwright/test'
import { setupLocale } from './helpers'

// The sidebar's What's New button can quote the action before Settings finishes loading.
const install = (page: Page) => page.getByRole('button', { name: 'Installer Picsou', exact: true })
const guide = (page: Page) => page.getByRole('dialog', { name: 'Installer Picsou', exact: true })

test.beforeEach(async ({ page }) => {
  await setupLocale(page)
})

for (const [device, userAgent, touchPoints, instruction] of [
  ['iPhone', 'iPhone Safari', 5, 'Sur l’écran d’accueil'],
  ['iPad in desktop mode', 'Macintosh Safari', 5, 'Ouvrir comme app web'],
  ['Windows Edge', 'Windows NT Chrome/150 Edg/150', 0, 'Microsoft Edge'],
  ['Windows Chrome', 'Windows NT Chrome/150', 0, 'Installer la page en tant qu’appli'],
  ['Android', 'Android Chrome/150', 5, 'Ajouter à l’écran d’accueil'],
  ['Mac', 'Macintosh Safari', 0, 'Ajouter au Dock'],
] as const) {
  test(`shows manual installation steps on ${device}`, async ({ page }) => {
    if (touchPoints) await page.setViewportSize({ width: 360, height: 800 })
    await page.addInitScript(({ userAgent, touchPoints }) => {
      Object.defineProperty(navigator, 'userAgent', { value: userAgent })
      Object.defineProperty(navigator, 'maxTouchPoints', { value: touchPoints })
    }, { userAgent, touchPoints })
    await page.goto('/settings')
    await install(page).click()
    await expect(guide(page)).toContainText(instruction)
    await expect(guide(page).getByRole('listitem')).toHaveCount(3)
    await page.keyboard.press('Escape')
    await expect(install(page)).toBeFocused()
  })
}

test('retains a one-shot browser prompt until Settings opens and respects dismissal', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/')
  // On a phone, Settings sits in the menu that the tab bar's More button opens.
  await page.getByRole('navigation', { name: 'Navigation principale' }).getByRole('button', { name: 'Plus', exact: true }).click()
  const settings = page.getByRole('dialog').getByRole('link', { name: 'Paramètres' })
  await expect(settings).toBeVisible()
  // Playwright's private context cannot install apps. Simulate only the browser event.
  const offerInstall = () => page.evaluate(() => {
    const offer = Object.assign(new Event('beforeinstallprompt', { cancelable: true }), {
      prompt: async () => {
        sessionStorage.setItem('prompted', String(Number(sessionStorage.getItem('prompted')) + 1))
        return { outcome: 'dismissed' }
      },
    })
    window.dispatchEvent(offer)
  })
  await offerInstall()
  await settings.click()
  await install(page).click()
  expect(await page.evaluate(() => sessionStorage.getItem('prompted'))).toBe('1')
  await expect(guide(page)).not.toBeVisible()
  // Chromium can immediately offer another prompt. A second click must still reach the guide.
  await offerInstall()
  await install(page).click()
  expect(await page.evaluate(() => sessionStorage.getItem('prompted'))).toBe('1')
  await expect(guide(page)).toBeVisible()
})

test('falls back to the guide if the saved prompt expires', async ({ page }) => {
  await page.goto('/settings')
  await expect(install(page)).toBeVisible()
  await page.evaluate(() => {
    window.dispatchEvent(Object.assign(new Event('beforeinstallprompt'), {
      prompt: async () => {
        sessionStorage.setItem('attempted', 'true')
        throw new Error('expired')
      },
    }))
  })
  await install(page).click()
  expect(await page.evaluate(() => sessionStorage.getItem('attempted'))).toBe('true')
  await expect(guide(page)).toBeVisible()
})

test('disables the action while confirming and hides it on acceptance', async ({ page }) => {
  await page.goto('/settings')
  await expect(install(page)).toBeVisible()
  await page.evaluate(() => {
    window.dispatchEvent(Object.assign(new Event('beforeinstallprompt'), {
      prompt: () => new Promise(resolve => {
        window.addEventListener('confirm-install', () => resolve({ outcome: 'accepted' }), { once: true })
      }),
    }))
  })
  await install(page).click()
  await expect(install(page)).toBeDisabled()
  await page.evaluate(() => window.dispatchEvent(new Event('confirm-install')))
  await expect(install(page)).toHaveCount(0)
})

test('hides installation as soon as the browser reports success', async ({ page }) => {
  await page.goto('/settings')
  await expect(install(page)).toBeVisible()
  await page.evaluate(() => window.dispatchEvent(new Event('appinstalled')))
  await expect(install(page)).toHaveCount(0)
})

test('omits the action when launched from the iOS home screen', async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, 'standalone', { value: true }))
  await page.goto('/settings')
  await expect(page.getByRole('heading', { name: 'Paramètres' })).toBeVisible()
  await expect(install(page)).toHaveCount(0)
})

test('explains HTTPS instead of offering unusable browser instructions', async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(window, 'isSecureContext', { value: false }))
  await page.goto('/settings')
  await install(page).click()
  await expect(guide(page)).toContainText('HTTPS')
  await expect(guide(page).getByRole('listitem')).toHaveCount(0)
})
