import { test, expect, type Locator, type Page } from '@playwright/test'
import { login, setupLocale } from './helpers'

// Issue #273: at phone widths, nothing may stick out of the screen or of the card that clips
// it. French labels are the longest the app ships, so the check runs in French.

/**
 * Visible elements of <main> whose right edge passes the edge of whatever clips them: the
 * viewport, or an ancestor with overflow other than visible. A strip that scrolls only
 * sideways is allowed to hold wider content, since the user can swipe to it.
 */
async function clippedElements(page: Page): Promise<string[]> {
  return page.getByRole('main').evaluate((main) => {
    const found: string[] = []
    for (const el of main.querySelectorAll<HTMLElement>('*')) {
      if (el.closest('svg, [aria-hidden="true"], .sr-only, .recharts-wrapper')) continue
      const style = getComputedStyle(el)
      const box = el.getBoundingClientRect()
      if (style.visibility === 'hidden' || box.width === 0 || box.height === 0) continue
      let limit = window.innerWidth
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const overflowX = getComputedStyle(a).overflowX
        const sidewaysScroller =
          (overflowX === 'auto' || overflowX === 'scroll') &&
          a.scrollWidth > a.clientWidth + 1 &&
          a.scrollHeight <= a.clientHeight + 1
        if (sidewaysScroller) { limit = Infinity; break }
        if (overflowX !== 'visible') limit = Math.min(limit, a.getBoundingClientRect().right)
      }
      if (box.right > limit + 1 && box.left < limit) {
        const label = (el.innerText || el.getAttribute('aria-label') || el.tagName).trim().slice(0, 40)
        found.push(`${label} (right ${Math.round(box.right)} > ${Math.round(limit)})`)
      }
    }
    return found
  })
}

async function open(page: Page, path: string) {
  await setupLocale(page)
  await page.goto(path)
  await page.waitForLoadState('networkidle')
}

// Each page with the label that used to be cut, waited for since demo data arrives late.
const PAGES = [
  // On a phone Settings is its list of sections, then each section on a page of its own.
  ['/settings', 'Diagnostics'],
  ['/settings?tab=appearance', 'Système'],
  ['/settings?tab=system', 'Comptes supprimés'],
  // Two-factor and the devices, whose buttons go under their text one to a row.
  ['/settings?tab=security', 'Appareils connectés'],
  // The situation's fields one to a row, and the sync times beside their remove buttons.
  ['/settings?tab=profile', 'Épargne et investissement'],
  ['/settings?tab=sync', 'Synchronisation bancaire quotidienne'],
  // The keys' revoke buttons under their text, and the assistant commands that scroll sideways
  // inside their block rather than widening the page.
  ['/settings?tab=api', 'Applications connectées'],
  // The sharing choices, three to a row, kept inside their card.
  ['/settings/family', 'Choisir'],
  // The score table, its note and parts one a line, then the allocation bars.
  ['/analysis', "Répartition par classe d'actifs"],
  ['/accounts/2', 'Ajouter'],
  // A property's characteristics, two to a row, and its address on one of its own.
  ['/accounts/11', 'Caractéristiques'],
  // An SCPI's position, whose labels wrap in a phone's half column.
  ['/accounts/13', 'Distribution annuelle par part'],
  // A loan's facts, two to a row, and its terms with the account it is tied to on a row of its own.
  ['/accounts/15', 'Compte de prélèvement'],
  // A loan to a relative: its facts, its curve's legend, and repayment rows with their menus.
  ['/accounts/16', 'Capital restant'],
  ['/goals', 'Apport immobilier'],
  // A goal's page, its months scrolling sideways inside their card.
  ['/goals/1', 'Mois par mois'],
] as const

test.describe('Phone layout (360px)', () => {
  test.use({ viewport: { width: 360, height: 800 } })

  for (const [path, label] of PAGES) {
    test(`nothing is clipped on ${path}`, async ({ page }) => {
      await open(page, path)
      await expect(page.getByRole('main').getByText(label).first()).toBeVisible()
      expect(await clippedElements(page)).toEqual([])
    })
  }

  // A label ended with an ellipsis is as lost as one past the edge: a filter read « Tous les
  // comp… », an operation's account « Compte Cou… ». The ellipsis on a control or a list row is
  // the shape that took (text-overflow, not overflow), so this looks for it in main.
  for (const [path, label] of [
    ['/budget/transactions', 'Filtres'],
    ['/budget/subscriptions', 'Récurrents'],
    ['/budget/envelopes', 'Loisirs'],
    ['/accounts', 'Comptes courants'],
    ['/goals', 'Apport immobilier'],
  ] as const) {
    test(`no label ends in an ellipsis on ${path}`, async ({ page }) => {
      await open(page, path)
      await expect(page.getByRole('main').getByText(label).first()).toBeVisible()
      const cut = await page.getByRole('main').evaluate((main) =>
        [...main.querySelectorAll<HTMLElement>('*')]
          .filter((el) => {
            const box = el.getBoundingClientRect()
            return box.width > 1 && getComputedStyle(el).textOverflow === 'ellipsis' && el.scrollWidth > el.clientWidth + 1
          })
          .map((el) => el.innerText.trim().slice(0, 40)),
      )
      expect(cut).toEqual([])
    })
  }

  test('goal names are shown in full, not cut with an ellipsis', async ({ page }) => {
    const isCut = (el: HTMLElement) => el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1
    await open(page, '/goals')
    for (const name of ['Voyage au Japon', 'Apport immobilier']) {
      const title = page.getByRole('main').getByText(name, { exact: true })
      await expect(title).toBeVisible()
      expect(await title.evaluate(isCut)).toBe(false)
    }
    await open(page, '/goals/1')
    const heading = page.getByRole('heading', { level: 1 })
    await expect(heading).toHaveText(/Voyage au Japon/)
    expect(await heading.evaluate(isCut)).toBe(false)
  })

  test('every language of the settings switch is on screen', async ({ page }) => {
    await open(page, '/settings?tab=appearance')
    for (const code of ['FR', 'EN', 'DE', 'ES']) {
      await expect(page.getByRole('main').getByRole('radio', { name: code, exact: true })).toBeInViewport({ ratio: 1 })
    }
  })

  test('account types sit on one swipeable row', async ({ page }) => {
    await open(page, '/accounts')
    await expect(page.getByRole('main').getByRole('tab', { name: 'Actions et fonds' })).toBeAttached()
    const tops = await page.getByRole('main').getByRole('tab').evaluateAll((tabs) =>
      new Set(tabs.map((tab) => Math.round(tab.getBoundingClientRect().top))).size,
    )
    expect(tops).toBe(1)
  })

  // The strip is narrower than the window (the page gutter), so the window alone cannot tell.
  const wholeInStrip = (tab: Locator) =>
    tab.evaluate((el) => {
      const strip = el.closest('.astryx-tab-strip')!.getBoundingClientRect()
      const box = el.getBoundingClientRect()
      return box.left >= strip.left - 0.5 && box.right <= strip.right + 0.5
    })

  test('the active budget section is scrolled into view', async ({ page }) => {
    await open(page, '/budget/envelopes')
    const sections = page.getByRole('navigation', { name: 'Budget' })
    await expect(sections.getByRole('link', { name: 'Enveloppes' })).toBeInViewport({ ratio: 1 })
    expect(await wholeInStrip(sections.getByRole('link', { name: 'Enveloppes' }))).toBe(true)
  })

  test('a deep link to a connector opens its page, under its name', async ({ page }) => {
    await open(page, '/sync?tab=cmes')
    await expect(page.getByRole('heading', { level: 1, name: 'Crédit Mutuel / CIC Épargne Salariale' })).toBeInViewport()
    await expect(page.getByRole('main').getByRole('link', { name: 'Retour' })).toHaveAttribute('href', '/sync')
  })

  test('a deep link to the shown accounts opens that page', async ({ page }) => {
    await open(page, '/sync?tab=visibility')
    await expect(page.getByRole('heading', { level: 1, name: 'Comptes affichés' })).toBeInViewport()
  })

  // The count of operations to classify arrives after the strip first revealed the current
  // section, and widens "Opérations": it used to push "Enveloppes" half out of the strip.
  test('the count arriving late keeps the current budget section whole', async ({ page }) => {
    await open(page, '/budget/envelopes')
    const sections = page.getByRole('navigation', { name: 'Budget' })
    await expect(sections.getByRole('link', { name: /^Opérations/ })).toContainText('3')
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))))
    expect(await wholeInStrip(sections.getByRole('link', { name: 'Enveloppes' }))).toBe(true)
  })

  // The global focus ring is drawn 4px outside the control (index.css), so a strip's overflow
  // must leave room for it above and below, or keyboard users lose sight of where they are.
  const STRIP_ITEMS = [
    ['/accounts', 'tab', 'Actions et fonds'],
    ['/budget/transactions', 'link', /^Opérations/],
  ] as const
  for (const [path, role, name] of STRIP_ITEMS) {
    test(`the focus ring of a ${role} in the ${path} strip is not cut`, async ({ page }) => {
      await open(page, path)
      const item = page.getByRole('main').getByRole(role, { name })
      await item.focus()
      const cut = await item.evaluate((el) => {
        if (!el.matches(':focus-visible')) return ['not focus-visible']
        const style = getComputedStyle(el)
        if (style.outlineStyle === 'none' || parseFloat(style.outlineWidth) < 2) {
          return [`outline suppressed (${style.outlineStyle} ${style.outlineWidth})`]
        }
        const reach = parseFloat(style.outlineOffset) + parseFloat(style.outlineWidth)
        const box = el.getBoundingClientRect()
        const sides: string[] = []
        for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
          const s = getComputedStyle(a)
          if (s.overflowX === 'visible' && s.overflowY === 'visible') continue
          const clip = a.getBoundingClientRect()
          const top = clip.top + a.clientTop
          if (box.top - reach < top - 0.5) sides.push(`top cut by ${a.tagName}`)
          if (box.bottom + reach > top + a.clientHeight + 0.5) sides.push(`bottom cut by ${a.tagName}`)
        }
        return sides
      })
      expect(cut).toEqual([])
    })
  }

  test('keyboard-focused Button, Switch, Selector, and date range show a focus ring', async ({ page }) => {
    // The width of the ring a field's frame draws around its focused control, 0 while none shows.
    // The ring is an inset shadow that eases in over 125 ms, hence the polling callers.
    const insetRing = (locator: Locator, frame: string) =>
      locator.evaluate((el, frameSelector) => {
        const style = getComputedStyle(el.closest(frameSelector)!)
        const spread = /0px 0px 0px (\d+(?:\.\d+)?)px inset/.exec(style.boxShadow)
        const visible = spread != null && !style.boxShadow.startsWith('rgba(0, 0, 0, 0)')
        return el.matches(':focus-visible') && visible ? parseFloat(spread[1]!) : 0
      }, frame)

    const readOutline = async (locator: ReturnType<Page['locator']>) => {
      await expect(locator).toBeVisible()
      await locator.focus()
      return locator.evaluate((el) => {
        const style = getComputedStyle(el)
        return {
          focusVisible: el.matches(':focus-visible'),
          outlineStyle: style.outlineStyle,
          outlineWidth: parseFloat(style.outlineWidth),
        }
      })
    }

    // The Budget settings' Switch and Selector are Astryx's: the focus lands on a control that is
    // invisible (the Switch's checkbox) or unringed (the Selector's button), and Astryx draws the
    // ring on the element around it. That ring is what must show, held to the same 2px.
    await open(page, '/settings?tab=budget')
    const main = page.getByRole('main')
    const toggle = main.getByRole('switch').first()
    await toggle.focus()
    const switchRing = await toggle.evaluate((el) => {
      const track = getComputedStyle(el.parentElement!.querySelector('.astryx-switch')!)
      return {
        focusVisible: el.matches(':focus-visible'),
        outlineStyle: track.outlineStyle,
        outlineWidth: parseFloat(track.outlineWidth),
      }
    })
    expect(switchRing.focusVisible, 'switch should match :focus-visible').toBe(true)
    expect(switchRing.outlineStyle, 'switch track outlineStyle').not.toBe('none')
    expect(switchRing.outlineWidth, 'switch track outlineWidth').toBeGreaterThanOrEqual(2)

    const selector = main.getByRole('combobox').first()
    await selector.focus()
    await expect.poll(() => insetRing(selector, '.astryx-selector')).toBeGreaterThanOrEqual(2)

    // A chosen range of dates is an Astryx DateRangeInput: its button takes the focus and the frame
    // around it draws the ring, the same inset shadow as the Selector's. Tab from the period choice
    // reaches it the way a keyboard user does.
    await open(page, '/budget/transactions')
    await page.getByRole('main').getByRole('radio', { name: 'Dates' }).click()
    await page.keyboard.press('Tab')
    const range = page.getByRole('main').getByRole('button', { name: /^Dates des opérations/ })
    await expect(range).toBeFocused()
    await expect.poll(() => insetRing(range, '.astryx-date-range-input')).toBeGreaterThanOrEqual(2)

    // The page's main action, an Astryx Button: Astryx draws its own ring, held to the same 2px.
    await open(page, '/accounts')
    const button = page.getByRole('main').getByRole('button', { name: 'Ajouter un compte' })
    const btnState = await readOutline(button)
    expect(btnState.focusVisible, 'button should match :focus-visible').toBe(true)
    expect(btnState.outlineStyle, 'button outlineStyle').not.toBe('none')
    expect(btnState.outlineWidth, 'button outlineWidth').toBeGreaterThanOrEqual(2)

    // Pointer click on a Button should not trigger :focus-visible (run last so pointer
    // modality cannot affect earlier :focus-visible checks).
    // Blur first: an element already focused by keyboard keeps :focus-visible when clicked.
    // The click opens a dialog that takes the focus away, so the state is read on the press,
    // when the button gains it. Left unset, the button was never focused, and the check fails.
    await button.evaluate((el) => {
      ;(el as HTMLElement).blur()
      el.addEventListener(
        'focus',
        () => {
          ;(window as { pointerFocusVisible?: boolean }).pointerFocusVisible = el.matches(':focus-visible')
        },
        { once: true },
      )
    })
    await button.click()
    expect(await page.evaluate(() => (window as { pointerFocusVisible?: boolean }).pointerFocusVisible)).toBe(false)
  })
})

// The gap left between the end of a page and the tab bar, and the content's side gutter.
const NAV_INSET = 16

/** The tab bar: the only fixed navigation landmark below 1024 px. */
const tabBar = (page: Page) => page.getByRole('navigation', { name: 'Navigation principale' })

/**
 * The content box of a page scrolled to its end: the main region scrolls, and the page column
 * inside it carries the gutters and the room kept for the tab bar.
 */
function contentBox(page: Page) {
  return page.getByRole('main').evaluate((main) => {
    main.scrollTop = main.scrollHeight
    const column = main.firstElementChild as HTMLElement
    const style = getComputedStyle(column)
    const box = column.getBoundingClientRect()
    return {
      left: box.left + parseFloat(style.paddingLeft),
      right: box.right - parseFloat(style.paddingRight),
      top: box.top + parseFloat(style.paddingTop),
      bottom: box.bottom - parseFloat(style.paddingBottom),
    }
  })
}

test.describe('Mobile layout', () => {
  test.use({ viewport: { width: 390, height: 844 } })

  test.beforeEach(async ({ page }) => {
    await login(page)
  })

  for (const route of ['/accounts', '/goals', '/settings']) {
    test(`the end of ${route} stays clear of the tab bar`, async ({ page }) => {
      await page.goto(route)
      await page.waitForLoadState('networkidle')
      const nav = (await tabBar(page).boundingBox())!
      const content = await contentBox(page)
      expect(content.bottom).toBeLessThanOrEqual(nav.y - NAV_INSET)
    })
  }

  test('the end of a page also clears a home-indicator safe area', async ({ page }) => {
    // Playwright's viewport has no safe area, so env(safe-area-inset-bottom) is 0 above;
    // a CDP override gives it the height of an iPhone home indicator.
    const safeArea = 34
    const cdp = await page.context().newCDPSession(page)
    await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { bottom: safeArea } })
    await page.goto('/accounts')
    await page.waitForLoadState('networkidle')
    const nav = (await tabBar(page).boundingBox())!
    const content = await contentBox(page)
    expect(content.bottom).toBeLessThanOrEqual(nav.y - NAV_INSET)
    // The tabs sit above the bar's safe-area padding, clear of the home indicator; this also
    // fails if the override had no effect.
    const tabs = (await tabBar(page).locator('> div').boundingBox())!
    expect(tabs.y + tabs.height).toBeLessThanOrEqual(page.viewportSize()!.height - safeArea)
    expect(nav.y + nav.height).toBe(page.viewportSize()!.height)
  })

  test('the tab bar spans the screen and page content keeps its gutter', async ({ page }) => {
    await page.goto('/accounts')
    const nav = (await tabBar(page).boundingBox())!
    expect(nav.x).toBe(0)
    expect(nav.width).toBe(page.viewportSize()!.width)
    const content = await contentBox(page)
    expect(content.left).toBe(NAV_INSET)
    expect(content.right).toBe(page.viewportSize()!.width - NAV_INSET)
  })

  test('More opens the menu, which reaches Famille and closes on the way', async ({ page }) => {
    await tabBar(page).getByRole('button', { name: 'Plus' }).click()
    const menu = page.getByRole('dialog')
    await menu.getByRole('link', { name: 'Famille' }).click()
    await page.waitForURL('**/family')
    await expect(menu).toBeHidden()
    // More stays lit: Famille is one of the pages it holds.
    await expect(tabBar(page).getByRole('button', { name: 'Plus' })).toHaveClass(/text-primary/)
    // By attribute: getByRole has no `current` option, and an unknown option is dropped, which
    // counted every link in the bar.
    await expect(tabBar(page).locator('[aria-current="page"]')).toHaveCount(0)
  })

  test('the top bar follows the page gutters on phones and tablets', async ({ page }) => {
    await page.goto('/accounts')
    const bar = page.getByRole('navigation', { name: 'Accès rapide' })
    const logo = bar.getByRole('img', { name: 'Picsou' })
    const eye = bar.getByRole('button', { name: /Masquer les montants|Afficher les montants/ })
    for (const width of [390, 768, 1023]) {
      await page.setViewportSize({ width, height: 844 })
      await expect(logo).toBeVisible()
      const content = await contentBox(page)
      const wordmark = (await logo.boundingBox())!
      const button = (await eye.boundingBox())!
      expect(wordmark.x).toBeCloseTo(content.left, 0)
      expect(button.x + button.width).toBeCloseTo(content.right, 0)
    }
    await page.setViewportSize({ width: 1024, height: 844 })
    await expect(bar).toBeHidden()
  })

  test('a phone held sideways keeps the page and the bars clear of its camera cutout', async ({ page }) => {
    // The insets of a recent iPhone in landscape, which Playwright's viewport does not have.
    const cutout = 62
    const cdp = await page.context().newCDPSession(page)
    await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { left: cutout, right: cutout, bottom: 20 } })
    const bar = page.getByRole('navigation', { name: 'Accès rapide' })
    for (const width of [667, 874]) {
      await page.setViewportSize({ width, height: 402 })
      await page.goto('/accounts')
      const content = await contentBox(page)
      expect(content.left).toBeGreaterThanOrEqual(cutout + NAV_INSET)
      expect(content.right).toBeLessThanOrEqual(width - cutout - NAV_INSET)
      const logo = (await bar.getByRole('img', { name: 'Picsou' }).boundingBox())!
      expect(logo.x).toBeCloseTo(content.left, 0)
      const eye = (await bar.getByRole('button', { name: /Masquer les montants|Afficher les montants/ }).boundingBox())!
      expect(eye.x + eye.width).toBeCloseTo(content.right, 0)
      // The tab bar spans the screen, its tabs between the insets.
      const tabs = (await tabBar(page).locator('> div').boundingBox())!
      expect(tabs.x).toBeGreaterThanOrEqual(cutout)
      expect(tabs.x + tabs.width).toBeLessThanOrEqual(width - cutout)
    }
  })

  test('the privacy eye stays in the top bar on every page', async ({ page }) => {
    for (const route of ['/', '/budget', '/settings']) {
      await page.goto(route)
      await expect(page.getByRole('navigation', { name: 'Accès rapide' })
        .getByRole('button', { name: /Masquer les montants|Afficher les montants/ })).toBeInViewport({ ratio: 1 })
    }
  })
})
