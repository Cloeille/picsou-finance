import { test, expect, type Locator, type Page } from '@playwright/test'
import { escapeRegExp, setupLocale } from './helpers'

// Cards are narrowest in the two-column grids at 768px and 1024px, where the sidebar takes a
// third of the screen, and on phones. The account pages are checked there too: their header
// sets the title beside up to three buttons. Names there must be shown in full rather than cut with an
// ellipsis, amounts must stay inside their card and off other text, and a donut must shrink to
// its card rather than lose its sides. French labels are the longest the app ships, so the checks
// run in French.

async function open(page: Page, path: string) {
  await setupLocale(page)
  await page.goto(path)
  await page.waitForLoadState('networkidle')
}

/** The Accounts page filtered on real estate, where the property summary lives. */
async function openRealEstate(page: Page) {
  await open(page, '/accounts')
  await page.getByRole('main').getByRole('tab', { name: 'Immobilier', exact: true }).click()
}

/**
 * The gain under the Real estate total. Its label is two text runs (the last word is kept with its
 * help icon), so the figure is found by its fact rather than by the label's text.
 */
function realEstateGain(page: Page) {
  return page.getByRole('main').locator('[data-fact="gain"]')
}

async function expectWhole(text: Locator) {
  await expect(text).toBeVisible()
  const cut = await text.evaluate(
    (el) => el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1,
  )
  expect(cut, `${await text.textContent()} is cut`).toBe(false)
}

/**
 * Text in <main> that a card cuts, that is drawn over other text or that a too narrow column
 * squeezes, one "text (cut)", "a / b (overlap)" or "text (squeezed)" entry each.
 *
 * Cut: the text's line boxes reach past an ancestor that clips them, the way a card with
 * `overflow: hidden` hides what spills out. An element that clips its own text on purpose
 * (`truncate`, `line-clamp`) is not counted here: `expectWhole` covers the names that must not
 * be cut. A strip that scrolls sideways may hold wider content, since the user swipes to it.
 *
 * Overlap: the line boxes of two elements' own text cross by more than 40% of the shorter line.
 * A line box spans the font's whole ascent and descent, so neighbouring lines of a tall face touch
 * without any glyph meeting; a real overlap covers most of a line.
 *
 * Squeezed: the text runs over three lines or more and none of them is 64px wide, a word or two a
 * line, the way a title crushed by its row's buttons ends up a letter a line. Lines hidden by
 * `line-clamp` still count, since the layout breaks them all the same.
 */
function textProblems(page: Page) {
  return page.getByRole('main').evaluate((main) => {
    type Box = { l: number; t: number; r: number; b: number }
    const shown = (el: Element) => {
      const box = el.getBoundingClientRect()
      if (box.width <= 1 || box.height <= 1) return false
      for (let n: Element | null = el; n; n = n.parentElement) {
        const cs = getComputedStyle(n)
        if (cs.visibility === 'hidden' || cs.display === 'none' || Number(cs.opacity) === 0) return false
        // Screen-reader-only text (`sr-only`) is clipped to 1px by design.
        if (cs.position === 'absolute' && (cs.clip !== 'auto' || /inset\(50%/.test(cs.clipPath))) return false
      }
      return true
    }
    const ownText = (el: Element) => [...el.childNodes].filter((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim())
    const leaves = [...main.querySelectorAll('*')].filter((el) => ownText(el).length > 0 && shown(el))
    const label = (el: Element) => (el.textContent ?? '').trim().replace(/\s+/g, ' ').slice(0, 40)
    // Each line box of an element's own text, cut to the ancestors that clip it.
    const lines = (el: Element): Box[] => {
      let boxes: Box[] = ownText(el).flatMap((node) => {
        const range = document.createRange()
        range.selectNodeContents(node)
        return [...range.getClientRects()].filter((r) => r.width > 0.5).map((r) => ({ l: r.left, t: r.top, r: r.right, b: r.bottom }))
      })
      for (let n: Element | null = el; n; n = n.parentElement) {
        if (getComputedStyle(n).overflow === 'visible') continue
        const c = n.getBoundingClientRect()
        boxes = boxes
          .map((x) => ({ l: Math.max(x.l, c.left), t: Math.max(x.t, c.top), r: Math.min(x.r, c.right), b: Math.min(x.b, c.bottom) }))
          .filter((x) => x.r - x.l > 0.5 && x.b - x.t > 0.5)
      }
      return boxes
    }
    const problems: string[] = []
    for (const el of leaves) {
      const range = document.createRange()
      range.selectNodeContents(el)
      const rects = [...range.getClientRects()].filter((r) => r.width > 0)
      if (rects.length === 0) continue
      // Fragments on one line share a top within a few pixels (a badge, a different font size).
      const tops = rects.map((r) => r.top).sort((a, b) => a - b)
      const lineCount = tops.filter((top, i) => i === 0 || top - tops[i - 1] > 4).length
      if (lineCount >= 3 && Math.max(...rects.map((r) => r.width)) < 64) problems.push(`${label(el)} (squeezed)`)
      if (getComputedStyle(el).overflowX !== 'visible') continue
      const left = Math.min(...rects.map((r) => r.left))
      const right = Math.max(...rects.map((r) => r.right))
      let lo = -Infinity
      let hi = Infinity
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const cs = getComputedStyle(a)
        if (cs.overflowX === 'visible') continue
        const strip = (cs.overflowX === 'auto' || cs.overflowX === 'scroll') && a.clientHeight <= 300 && a.scrollWidth > a.clientWidth + 1
        if (strip) break
        const c = a.getBoundingClientRect()
        lo = Math.max(lo, c.left)
        hi = Math.min(hi, c.right)
      }
      if (left < lo - 1 || right > hi + 1) problems.push(`${label(el)} (cut)`)
    }
    const lined = leaves.map((el) => ({ el, boxes: lines(el) })).filter((x) => x.boxes.length > 0)
    for (let i = 0; i < lined.length; i++) {
      for (let j = i + 1; j < lined.length; j++) {
        const a = lined[i]
        const b = lined[j]
        if (a.el.contains(b.el) || b.el.contains(a.el)) continue
        const crossed = a.boxes.some((x) => b.boxes.some((y) => {
          const w = Math.min(x.r, y.r) - Math.max(x.l, y.l)
          const h = Math.min(x.b, y.b) - Math.max(x.t, y.t)
          return w > 2 && h > 0.4 * Math.min(x.b - x.t, y.b - y.t)
        }))
        if (crossed) problems.push(`${label(a.el)} / ${label(b.el)} (overlap)`)
      }
    }
    return problems
  })
}

/**
 * Waits for `anchor`, which only shows once the page's data has arrived, then for no text to be
 * cut or overlapping. Cards fade and zoom in, and text still at opacity 0 is skipped, so the
 * check waits for every finite animation to end; without that it passed on a page whose amounts
 * were cut, before the cards had appeared. Spinners never end and are left out.
 */
async function expectTextWhole(page: Page, anchor: Locator) {
  await expect(anchor).toBeVisible()
  await page.waitForFunction(() =>
    document.getAnimations().every((a) => a.playState !== 'running' || a.effect?.getComputedTiming().endTime === Infinity),
  )
  await expect.poll(() => textProblems(page)).toEqual([])
}

/**
 * The state of each donut drawn in <main>: "drawing" while the entry animation has not reached
 * its last quarter, then "cut" when a slice reaches past the chart's edge, where the SVG clips
 * it, "crowded" when a line of the label in the hole comes within 6px of the ring, or "ok".
 * The geometry box of a path ignores that clipping. Slices appear only once the data has
 * arrived, so a page whose donut has not rendered yet returns no entry at all.
 */
function ringStates(page: Page) {
  // The main region by role: AppShell draws it as a `role="main"` element, not a <main> tag.
  return page.getByRole('main').locator('svg.recharts-surface').evaluateAll((charts) =>
    charts.flatMap((chart) => {
      const slices = [...chart.querySelectorAll('.recharts-pie-sector path')]
      if (slices.length === 0) return []
      const frame = chart.getBoundingClientRect()
      const boxes = slices.map((slice) => slice.getBoundingClientRect())
      const left = Math.min(...boxes.map((b) => b.left))
      const right = Math.max(...boxes.map((b) => b.right))
      const top = Math.min(...boxes.map((b) => b.top))
      const bottom = Math.max(...boxes.map((b) => b.bottom))
      // Once the sweep passes three quarters, the ring touches all four sides of its box.
      if (Math.abs(right - left - (bottom - top)) > 2) return ['drawing']
      const fits = left >= frame.left - 1 && right <= frame.right + 1
        && top >= frame.top - 1 && bottom <= frame.bottom + 1
      if (!fits) return ['cut']
      // Each line of the label in the hole: its corners and edge midpoints, pushed 6px further
      // from the centre, must stay off the ring.
      const cx = Number(slices[0].getAttribute('cx'))
      const cy = Number(slices[0].getAttribute('cy'))
      const lines = [...chart.querySelectorAll<SVGGraphicsElement>('.recharts-pie > text tspan')]
      const inRing = (x: number, y: number) => {
        const r = Math.hypot(x - cx, y - cy)
        const k = r === 0 ? 1 : (r + 6) / r
        const point = new DOMPoint(cx + (x - cx) * k, cy + (y - cy) * k)
        return slices.some((slice) => (slice as SVGGeometryElement).isPointInFill(point))
      }
      for (const line of lines) {
        const { x, y, width: w, height: h } = line.getBBox()
        const xs = [x, x + w / 2, x + w]
        const ys = [y, y + h / 2, y + h]
        if (xs.some((px) => ys.some((py) => inRing(px, py)))) return ['crowded']
      }
      return ['ok']
    }),
  )
}

test.describe('Two-column cards at 768px', () => {
  test.use({ viewport: { width: 768, height: 1024 } })

  test('the donut of the envelopes fits its card', async ({ page }) => {
    await open(page, '/budget/envelopes')
    // The page draws one donut; waiting for exactly one "ok" also fails when none renders.
    await expect.poll(() => ringStates(page)).toEqual(['ok'])
  })

  test('the home allocation, goals and debts fit their cards', async ({ page }) => {
    await open(page, '/')
    const main = page.getByRole('main')
    for (const name of ['Actions et fonds', 'Comptes courants', 'Apport immobilier', 'Prêt immobilier']) {
      await expectWhole(main.getByText(name, { exact: true }))
    }
    await expectTextWhole(page, main.getByRole('heading', { name: 'Dettes', exact: true }))
  })

  test('holding names keep their room beside the value', async ({ page }) => {
    await open(page, '/accounts')
    const name = page.getByRole('main').getByRole('listitem').getByText('iShares Core S&P 500', { exact: true })
    await name.scrollIntoViewIfNeeded()
    await expectTextWhole(page, name)
  })

  test('asset classes in the budget allocation are shown in full', async ({ page }) => {
    await open(page, '/budget/envelopes')
    for (const name of ['Comptes courants', 'Épargne', 'Investissement']) {
      await expectWhole(page.getByRole('main').getByText(name, { exact: true }))
    }
  })

  test('recurring totals stay inside their cards', async ({ page }) => {
    await open(page, '/budget/subscriptions')
    // The income group's header carries its monthly total, the widest line beside a group's name.
    await expectTextWhole(page, page.getByRole('main').getByText('Revenus', { exact: true }))
  })

  test('the appearance settings fit their cards', async ({ page }) => {
    await open(page, '/settings')
    await expectTextWhole(page, page.getByRole('main').getByRole('button', { name: 'Système', exact: true }))
  })

  test('the contributors podium fits the page', async ({ page }) => {
    await open(page, '/settings/contributors')
    await expectTextWhole(page, page.getByRole('list', { name: 'Les trois premiers contributeurs' }))
  })

  test('the instance settings fit their cards', async ({ page }) => {
    await open(page, '/settings')
    await page.getByRole('main').getByRole('tab', { name: 'Espace et système', exact: true }).click()
    await expectTextWhole(page, page.getByRole('main').getByText("Gérer les réglages de l'instance Picsou", { exact: true }))
  })

  // Demo accounts, by id: a PEA and a current account, each with Edit and a menu beside its title.
  for (const [path, title] of [['/accounts/2', 'PEA BoursoBank'], ['/accounts/4', 'Compte Courant BNP']]) {
    test(`the title of ${title} keeps its room beside its buttons`, async ({ page }) => {
      await open(page, path)
      const heading = page.getByRole('heading', { level: 1, name: title })
      await expectWhole(heading)
      await expectTextWhole(page, heading)
    })
  }

  test('the loan figures fit their cards', async ({ page }) => {
    await open(page, '/accounts/15')
    await expectTextWhole(page, page.getByRole('main').getByText('Montant emprunté', { exact: true }))
  })

  test('the repayments of a loan to a relative keep their dates whole', async ({ page }) => {
    await open(page, '/accounts/17')
    await expectTextWhole(page, page.getByRole('main').getByText('Prêté', { exact: true }))
  })
})

test.describe('Two-column cards at 1024px', () => {
  test.use({ viewport: { width: 1024, height: 768 } })

  test('envelope names are shown in full', async ({ page }) => {
    await open(page, '/budget/envelopes')
    for (const name of ['Courses', 'Logement', 'Transport', 'Loisirs', 'Abonnements', 'Restaurants']) {
      await expectWhole(page.getByRole('main').getByRole('link', { name, exact: true }))
    }
  })

  test('the parts of the amount left stay inside their card', async ({ page }) => {
    await open(page, '/budget')
    // The longest label of the parts, in three columns at this width.
    await expectTextWhole(page, page.getByRole('main').getByText("Envoyé vers d'autres comptes", { exact: true }))
  })

  test('each transaction to categorize keeps its merchant and date in view', async ({ page }) => {
    await open(page, '/budget/transactions?show=toReview')
    const main = page.getByRole('main')
    for (const name of ['Amazon', 'SNCF', 'Boulangerie du Coin']) {
      await expectWhole(main.getByText(name, { exact: true }))
    }
    // Choosing the category is the whole gesture: its field must read in full beside the amount.
    await expectTextWhole(page, main.getByText('Choisir une catégorie', { exact: true }).first())
  })

  test('the real-estate gain fits its card', async ({ page }) => {
    await openRealEstate(page)
    await expectTextWhole(page, realEstateGain(page))
  })

  test('the credit card figures fit their card', async ({ page }) => {
    await open(page, '/accounts/12')
    await expectTextWhole(page, page.getByRole('main').getByText('Montant à payer', { exact: true }))
  })
})

test.describe('Phones at 360px', () => {
  test.use({ viewport: { width: 360, height: 800 } })

  test('account names wrap instead of being cut, beside their amounts', async ({ page }) => {
    await open(page, '/accounts')
    const main = page.getByRole('main')
    // The account grid cut these to "Compte Cour…" on a phone.
    for (const name of ['Compte Courant BoursoBank', 'LEP La Banque Postale', 'Résidence principale', 'Carte Air France KLM']) {
      await expectWhole(main.getByText(name, { exact: true }))
    }
    await expectTextWhole(page, main.getByRole('heading', { name: 'Comptes courants', exact: true }))
    await expectTextWhole(page, main.getByRole('heading', { name: 'Dettes', exact: true }))
  })

  test('the real-estate gain fits its card', async ({ page }) => {
    await openRealEstate(page)
    await expectTextWhole(page, realEstateGain(page))
  })

  test('connector names wrap instead of being cut', async ({ page }) => {
    await open(page, '/sync')
    const main = page.getByRole('main')
    // The longest names and group heading the connections list has in French.
    for (const name of ['Crédit Mutuel / CIC Épargne Salariale', 'BNP Paribas / Hello bank!', 'Importer depuis un autre logiciel']) {
      const text = main.getByText(name, { exact: true })
      await text.scrollIntoViewIfNeeded()
      await expectWhole(text)
      await expectTextWhole(page, text)
    }
  })

  test('position names wrap instead of being cut, under the names of their figures', async ({ page }) => {
    await open(page, '/accounts')
    const main = page.getByRole('main')
    // A plain-string label is cut on one line by the list ("iShares Core MSCI…").
    const name = main.getByRole('listitem').getByText('iShares Core MSCI World', { exact: true })
    await name.scrollIntoViewIfNeeded()
    await expectWhole(name)
    await expectTextWhole(page, name)
    await expectTextWhole(page, main.getByText('Valeur et plus-value latente', { exact: true }))
  })

  for (const period of ['Cycle', 'Année']) {
    test(`category names are shown in full (${period})`, async ({ page }) => {
      await open(page, '/budget')
      await page.getByRole('main').getByRole('radio', { name: period, exact: true }).click()
      for (const name of ['Logement', 'Courses', 'Restaurants', 'Abonnements']) {
        const row = page.getByRole('main').getByRole('link', { name: new RegExp(`^${escapeRegExp(name)}\\b`) })
        await expectWhole(row.getByText(name, { exact: true }))
      }
    })
  }
})
