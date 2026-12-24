import { test, expect, type Locator } from '@playwright/test'

// The "Add account" dialog: a fixed-height panel whose source list scrolls under its search.
// Every row is a logo, a name (and, for the ways that are not a connection, a line saying what
// they add) and an arrow. Long copy (German, Spanish) must wrap inside the row, never push the
// arrow out of the dialog or make it scroll sideways.

const LOCALES = ['fr', 'en', 'de', 'es'] as const
const WIDTHS = [375, 768, 1280] as const
const ADD_BUTTON = /^(Ajouter un compte|Add account|Konto hinzufügen|Añadir cuenta)$/i

async function measureRows(dialog: Locator) {
  return dialog.evaluate((dlg) => {
    const dialogBox = dlg.getBoundingClientRect()
    return [...dlg.querySelectorAll<HTMLElement>('li')]
      .filter((row) => row.querySelector('svg[data-slot="source-arrow"]'))
      .map((row) => {
        const box = row.getBoundingClientRect()
        const arrow = row.querySelector('svg[data-slot="source-arrow"]')!.getBoundingClientRect()
        const texts = [...row.querySelectorAll('span')].filter((span) => span.childElementCount === 0 && span.textContent?.trim())
        return {
          label: row.innerText.replace(/\s+/g, ' ').trim(),
          rowInsideDialog: box.left >= dialogBox.left - 1 && box.right <= dialogBox.right + 1,
          arrowGap: Math.round(dialogBox.right - arrow.right),
          arrowCentreOffset: Math.round(arrow.top + arrow.height / 2 - (box.top + box.height / 2)),
          arrowWidth: Math.round(arrow.width),
          textClear: texts.every((span) => span.getBoundingClientRect().right <= arrow.left),
          textCut: texts.some((span) => span.scrollWidth > span.clientWidth + 1),
        }
      })
  })
}

for (const locale of LOCALES) {
  for (const width of WIDTHS) {
    test(`source rows keep their arrow aligned and inside the dialog (${locale}, ${width}px)`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 })
      await page.addInitScript((lng) => {
        localStorage.setItem('picsou-locale', lng)
        localStorage.setItem('picsou-app', JSON.stringify({
          state: { sidebarCollapsed: false, dateFormat: 'locale', sidebarStyle: 'current', hasSeenSidebarStylePrompt: true },
          version: 0,
        }))
      }, locale)
      await page.goto('/accounts')
      await page.waitForLoadState('networkidle')
      await page.getByRole('button', { name: ADD_BUTTON }).first().click()
      const dialog = page.getByRole('dialog')
      await expect(dialog).toBeVisible()
      // The dialog scales in: measured mid-animation its box is a few percent short, and the
      // height check below would compare a transformed box with a settled one.
      await dialog.evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished)))
      const height = (await dialog.boundingBox())!.height

      const rows = await measureRows(dialog)
      expect(rows.length).toBeGreaterThan(10)
      expect(rows.filter((r) => !r.rowInsideDialog || !r.textClear || r.textCut)).toEqual([])
      // Same arrow position, size and vertical centring on every row, whatever the copy length.
      expect(new Set(rows.map((r) => r.arrowGap)).size).toBe(1)
      expect(new Set(rows.map((r) => r.arrowWidth)).size).toBe(1)
      expect(rows.every((r) => Math.abs(r.arrowCentreOffset) <= 1)).toBe(true)
      expect(await dialog.evaluate((dlg) => dlg.scrollWidth > dlg.clientWidth + 1)).toBe(false)

      // A name the list lacks offers the European bank search, and the dialog keeps its height.
      await dialog.getByRole('searchbox').fill('Crédit Agricole')
      const searchRows = await measureRows(dialog)
      expect(searchRows).toHaveLength(1)
      expect(searchRows[0].label).toContain('Crédit Agricole')
      expect((await dialog.boundingBox())!.height).toBe(height)
    })
  }
}
