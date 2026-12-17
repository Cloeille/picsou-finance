import { test, expect, type Page } from '@playwright/test'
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
  ['/settings', 'Système'],
  ['/settings/family', 'Sélectionner'],
  ['/analysis', 'Score de composition'],
  ['/accounts/2', '+ Ajouter'],
  ['/goals', 'Apport immobilier'],
  ['/goals/1/calendar', 'Voyage au Japon'],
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

  test('goal names are shown in full, not cut with an ellipsis', async ({ page }) => {
    const isCut = (el: HTMLElement) => el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1
    await open(page, '/goals')
    for (const name of ['Voyage au Japon', 'Apport immobilier']) {
      const title = page.getByRole('main').getByText(name, { exact: true })
      await expect(title).toBeVisible()
      expect(await title.evaluate(isCut)).toBe(false)
    }
    await open(page, '/goals/1/calendar')
    const heading = page.getByRole('heading', { level: 1 })
    await expect(heading).toHaveText(/Voyage au Japon/)
    expect(await heading.evaluate(isCut)).toBe(false)
  })

  test('every language of the settings switch is on screen', async ({ page }) => {
    await open(page, '/settings')
    for (const code of ['FR', 'EN', 'DE', 'ES']) {
      await expect(page.getByRole('main').getByRole('button', { name: code, exact: true })).toBeInViewport({ ratio: 1 })
    }
  })

  test('sync providers sit on one swipeable row', async ({ page }) => {
    await open(page, '/sync')
    await expect(page.getByRole('tab', { name: 'Tous les comptes actuels' })).toBeAttached()
    const tops = await page.getByRole('tab').evaluateAll((tabs) =>
      new Set(tabs.map((tab) => Math.round(tab.getBoundingClientRect().top))).size,
    )
    expect(tops).toBe(1)
  })

  test('account types sit on one swipeable row', async ({ page }) => {
    await open(page, '/accounts')
    await expect(page.getByRole('main').getByRole('tab', { name: 'Actions et fonds' })).toBeAttached()
    const tops = await page.getByRole('main').getByRole('tab').evaluateAll((tabs) =>
      new Set(tabs.map((tab) => Math.round(tab.getBoundingClientRect().top))).size,
    )
    expect(tops).toBe(1)
  })

  test('the active budget section is scrolled into view', async ({ page }) => {
    await open(page, '/budget/review')
    await expect(page.getByRole('link', { name: /À catégoriser/ })).toBeInViewport({ ratio: 1 })
  })

  test('a deep link to the CMES sync tab shows its tab and panel', async ({ page }) => {
    await open(page, '/sync?tab=cmes')
    const tab = page.getByRole('tab', { name: 'Crédit Mutuel / CIC Épargne Salariale' })
    await expect(tab).toHaveAttribute('aria-selected', 'true')
    await expect(tab).toBeInViewport({ ratio: 1 })
    await expect(page.getByRole('tabpanel')).not.toBeEmpty()
  })

  test('a deep link to the accounts sync tab shows that tab', async ({ page }) => {
    await open(page, '/sync?tab=visibility')
    const tab = page.getByRole('tab', { name: 'Tous les comptes actuels' })
    await expect(tab).toHaveAttribute('aria-selected', 'true')
    await expect(tab).toBeInViewport({ ratio: 1 })
  })

  test('a deep-linked sync tab stays in view when the phone turns upright', async ({ page }) => {
    await page.setViewportSize({ width: 844, height: 390 })
    await open(page, '/sync?tab=visibility')
    const tab = page.getByRole('tab', { name: 'Tous les comptes actuels' })
    await expect(tab).toHaveAttribute('aria-selected', 'true')
    await page.setViewportSize({ width: 390, height: 844 })
    await expect(tab).toBeInViewport({ ratio: 1 })
  })

  test('selecting a half-hidden sync tab brings it fully into view', async ({ page }) => {
    await open(page, '/sync')
    await expect(page.getByRole('tab', { name: 'Banques', exact: true })).toHaveAttribute('aria-selected', 'true')
    const tabs = page.getByRole('tab')
    const strip = page.getByRole('tablist').locator('xpath=..')
    // Swipe so the first tab whose middle is past the right edge shows only its first half there.
    // A tab that overflows by less than half would need a negative swipe, so it can't be picked.
    const stripBox = (await strip.boundingBox())!
    const stripRight = stripBox.x + stripBox.width
    const i = await tabs.evaluateAll((all, right) => all.findIndex((tab) => {
      const box = tab.getBoundingClientRect()
      return box.left + box.width / 2 > right
    }), stripRight)
    const hidden = (await tabs.nth(i).boundingBox())!
    const shift = Math.round(hidden.x + hidden.width / 2 - stripRight)
    // The default Banks tab is no longer first, so the strip may already be scrolled.
    const startScroll = await strip.evaluate((s) => s.scrollLeft)
    await strip.hover()
    await page.mouse.wheel(shift, 0)
    await expect.poll(() => strip.evaluate((s) => s.scrollLeft)).toBe(startScroll + shift)
    const box = (await tabs.nth(i).boundingBox())!
    // A real pointer press on the visible half: Playwright's click() would scroll the tab into view itself.
    await page.mouse.click(box.x + 8, box.y + box.height / 2)
    const tab = tabs.nth(i)
    await expect(tab).toHaveAttribute('aria-selected', 'true')
    await expect(tab).toBeInViewport({ ratio: 1 })
  })

  test('content loading late does not undo a swipe on the budget sections', async ({ page }) => {
    await open(page, '/budget/review')
    await expect(page.getByRole('link', { name: /À catégoriser/ })).toBeInViewport({ ratio: 1 })
    const nav = page.getByRole('main').locator('nav')
    const strip = nav.locator('xpath=..')
    await strip.hover()
    await page.mouse.wheel(-2000, 0)
    await expect.poll(() => strip.evaluate((s) => s.scrollLeft)).toBe(0)
    // Stands in for a late response widening a section, like the review-count badge arriving.
    await nav.evaluate((n) => { n.querySelector('a')!.append(' (12)') })
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))))
    expect(await strip.evaluate((s) => s.scrollLeft)).toBe(0)
  })

  // The global focus ring is drawn 4px outside the control (index.css), so a strip's overflow
  // must leave room for it above and below, or keyboard users lose sight of where they are.
  const STRIP_ITEMS = [
    ['/accounts', 'tab', 'Actions et fonds'],
    ['/budget/review', 'link', /À catégoriser/],
    ['/sync?tab=visibility', 'tab', 'Tous les comptes actuels'],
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

  test('keyboard-focused Button, Switch, NativeSelect, and Input render the global focus outline', async ({ page }) => {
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

    await open(page, '/budget/settings')
    for (const slot of ['switch', 'select-trigger'] as const) {
      const state = await readOutline(page.getByRole('main').locator(`[data-slot="${slot}"]:not([disabled])`).first())
      expect(state.focusVisible, `${slot} should match :focus-visible`).toBe(true)
      expect(state.outlineStyle, `${slot} outlineStyle`).not.toBe('none')
      expect(state.outlineWidth, `${slot} outlineWidth`).toBeGreaterThanOrEqual(2)
    }

    await open(page, '/budget/transactions')
    const inputState = await readOutline(page.getByRole('main').locator('[data-slot="input"]:not([disabled])').first())
    expect(inputState.focusVisible, 'input should match :focus-visible').toBe(true)
    expect(inputState.outlineStyle, 'input outlineStyle').not.toBe('none')
    expect(inputState.outlineWidth, 'input outlineWidth').toBeGreaterThanOrEqual(2)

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

  test('the privacy eye stays in the top bar on every page', async ({ page }) => {
    for (const route of ['/', '/budget', '/settings']) {
      await page.goto(route)
      await expect(page.getByRole('navigation', { name: 'Accès rapide' })
        .getByRole('button', { name: /Masquer les montants|Afficher les montants/ })).toBeInViewport({ ratio: 1 })
    }
  })
})
