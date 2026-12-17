import { test, expect, type Page } from '@playwright/test'
import { setupLocale } from './helpers'

// The app shell scrolls one element, its main region (AppShell's role="main"), and draws no scrollbar
// anywhere. The document itself must never scroll: when something sticks out of the shell, the
// window grows a second scrollbar next to the column's, and with scrollbars hidden the whole
// layout would slide up once the column reaches its end.

// Playwright starts headless Chromium with --hide-scrollbars, which would hide a scrollbar the app
// draws and make the "no scrollbar drawn" checks pass whatever the CSS says.
test.use({ launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] } })

async function open(page: Page, path: string, ready: (page: Page) => Promise<void>) {
  await setupLocale(page)
  await page.goto(path)
  await page.waitForLoadState('networkidle')
  await ready(page)
}

const mainText = (text: string) => async (page: Page) => {
  await expect(page.getByRole('main').getByText(text).first()).toBeVisible()
}

/** How far the document scrolls past the window, in pixels. */
const documentOverflow = (page: Page) =>
  page.evaluate(() => {
    const root = document.scrollingElement!
    return { down: root.scrollHeight - root.clientHeight, sideways: root.scrollWidth - root.clientWidth }
  })

/** Every element that reserves room for a scrollbar, with the room it takes. */
const elementsDrawingAScrollbar = (page: Page) =>
  page.evaluate(() => {
    const found: string[] = []
    for (const el of [document.documentElement, ...document.querySelectorAll<HTMLElement>('body *')]) {
      const style = getComputedStyle(el)
      if (!/auto|scroll/.test(style.overflowX + style.overflowY)) continue
      const borderX = parseFloat(style.borderLeftWidth) + parseFloat(style.borderRightWidth)
      const borderY = parseFloat(style.borderTopWidth) + parseFloat(style.borderBottomWidth)
      // The root's scrollbar belongs to the window: its room is the window minus the root's client box.
      const barX = el === document.documentElement ? window.innerWidth - el.clientWidth : el.offsetWidth - el.clientWidth - borderX
      const barY = el === document.documentElement ? window.innerHeight - el.clientHeight : el.offsetHeight - el.clientHeight - borderY
      if (barX > 0.5 || barY > 0.5) found.push(`${el.tagName}.${String(el.className).slice(0, 60)} (${barX}x${barY})`)
    }
    return found
  })

/** The vertical scroll position of the element that scrolls the page content: the main region. */
const contentScrollTop = (page: Page) =>
  page.getByRole('main').evaluate((main) => {
    const scroller = [main as HTMLElement, ...main.querySelectorAll<HTMLElement>('*')].find((el) =>
      /auto|scroll/.test(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight)
    if (!scroller) throw new Error('nothing scrolls in the main region')
    return scroller.scrollTop
  })

const DESKTOP_PAGES = [
  // The cash-flow diagram's screen-reader table used to stretch the document by its full height.
  // The diagram is on the month's page since the cash flow stopped being a tab of its own, folded
  // until asked for: open it, since its table is what this guards.
  ['/budget', async (page: Page) => {
    await page.getByRole('main').getByRole('button', { name: 'Afficher le diagramme' }).click()
    await expect(page.getByRole('main').locator('figure table')).toBeAttached()
  }],
  ['/budget/transactions', async (page: Page) => { await expect(page.getByRole('main').getByRole('combobox', { name: 'Compte' })).toBeVisible() }],
  ['/', mainText('Patrimoine net')],
  ['/accounts', mainText('Actions et fonds')],
] as const

test.describe('App shell scrolling (desktop)', () => {
  test.use({ viewport: { width: 1480, height: 900 } })

  for (const [path, ready] of DESKTOP_PAGES) {
    test(`only the content column scrolls on ${path}, with no scrollbar drawn`, async ({ page }) => {
      await open(page, path, ready)
      expect(await documentOverflow(page)).toEqual({ down: 0, sideways: 0 })
      expect(await elementsDrawingAScrollbar(page)).toEqual([])
    })
  }

  test('the content column still scrolls with the wheel and the keyboard', async ({ page }) => {
    await open(page, '/budget', DESKTOP_PAGES[0][1])
    const heading = page.getByRole('heading', { level: 1 })
    const box = (await heading.boundingBox())!
    await page.mouse.move(box.x + box.width / 2, box.y + 200)
    await page.mouse.wheel(0, 400)
    await expect.poll(() => contentScrollTop(page)).toBeGreaterThan(0)

    await page.getByRole('main').evaluate((main) => [main as HTMLElement, ...main.querySelectorAll<HTMLElement>('*')].forEach((el) => { el.scrollTop = 0 }))
    await heading.click()
    await page.keyboard.press('PageDown')
    await expect.poll(() => contentScrollTop(page)).toBeGreaterThan(0)
  })

  test.describe('in a short window', () => {
    test.use({ viewport: { width: 1280, height: 600 } })

    // The menu may be taller than the window here: it scrolls on its own instead of the document.
    test('the document does not scroll and the account menu stays reachable', async ({ page }) => {
      await open(page, '/budget', async (p) => { await expect(p.getByRole('main').getByRole('heading', { level: 1, name: 'Budget' })).toBeVisible() })
      expect(await documentOverflow(page)).toEqual({ down: 0, sideways: 0 })
      expect(await elementsDrawingAScrollbar(page)).toEqual([])
      const account = page.getByRole('navigation').getByRole('button', { name: 'Mon compte' })
      await account.scrollIntoViewIfNeeded()
      await expect(account).toBeInViewport({ ratio: 1 })
    })
  })
})

test.describe('App shell scrolling (phone)', () => {
  test.use({ viewport: { width: 360, height: 800 } })

  test('a strip wider than the screen still scrolls sideways, with no scrollbar drawn', async ({ page }) => {
    // The account types: eight tabs on a 360px screen. Connections used to be the strip here, a
    // tab per connector, until they became a list.
    await open(page, '/accounts', async (p) => { await expect(p.getByRole('main').getByRole('tab', { name: 'Dettes' })).toBeAttached() })
    expect(await documentOverflow(page)).toEqual({ down: 0, sideways: 0 })
    expect(await elementsDrawingAScrollbar(page)).toEqual([])
    // The strip is whichever box around the tabs scrolls sideways (Astryx names its classes
    // itself): marked once, then read and scrolled through that mark.
    await page.getByRole('main').getByRole('tablist').first().evaluate((el) => {
      let node: HTMLElement | null = el as HTMLElement
      while (node && !/auto|scroll/.test(getComputedStyle(node).overflowX)) node = node.parentElement
      if (!node) throw new Error('no strip scrolls the tabs')
      node.dataset.e2eStrip = ''
      // Start from its left end so there is room to go.
      node.scrollLeft = 0
    })
    const strip = page.locator('[data-e2e-strip]')
    const scrollLeft = () => strip.evaluate((el) => el.scrollLeft)
    // Aim at the strip's visible box, not the tab list's centre, which may lie off-screen.
    const box = (await strip.boundingBox())!
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
    await page.mouse.wheel(300, 0)
    await expect.poll(scrollLeft).toBeGreaterThan(0)
  })
})
