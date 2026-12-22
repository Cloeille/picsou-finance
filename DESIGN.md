---
name: Picsou
description: Self-hosted personal-finance dashboard — credible, calm, private.
colors:
  vault-light: "oklch(1 0 0)"
  vault-dark: "oklch(0.22 0 0)"
  card-light: "oklch(1 0 0)"
  card-dark: "oklch(0.26 0 0)"
  emerald: "oklch(0.471 0.094 166.5)"
  emerald-dark: "oklch(0.75 0.13 166)"
  emerald-foreground: "oklch(1 0 0)"
  emerald-foreground-dark: "oklch(0.256 0.046 168.5)"
  ledger-ink: "oklch(0.145 0 0)"
  ledger-ink-dark: "oklch(0.93 0 0)"
  quiet-slate: "oklch(0.45 0 0)"
  quiet-slate-dark: "oklch(0.72 0 0)"
  soft-secondary: "oklch(0.967 0.001 286.375)"
  soft-secondary-dark: "oklch(0.32 0 0)"
  muted-surface: "oklch(0.97 0 0)"
  muted-surface-dark: "oklch(0.32 0 0)"
  alert-red: "oklch(0.577 0.245 27.325)"
  alert-red-dark: "oklch(0.704 0.191 22.216)"
  hairline-border: "oklch(0.922 0 0)"
  growth-green-1: "oklch(0.845 0.143 164.978)"
  growth-green-2: "oklch(0.696 0.17 162.48)"
  growth-green-3: "oklch(0.596 0.145 163.225)"
  growth-green-4: "oklch(0.508 0.118 165.612)"
  growth-green-5: "oklch(0.432 0.095 166.913)"
  focus-ring: "oklch(0.471 0.094 166.5)"
typography:
  display:
    fontFamily: "'Picsou Text', 'Hubot Sans Variable', sans-serif"
    fontWeight: 700
  heading:
    fontFamily: "'Libre Franklin Variable', sans-serif"
    fontWeight: 700
  body:
    fontFamily: "'Picsou Text', 'Hubot Sans Variable', sans-serif"
    fontSize: "0.875rem"
    fontWeight: 400
    lineHeight: 1.6
  label:
    fontFamily: "'Picsou Text', 'Hubot Sans Variable', sans-serif"
    fontSize: "0.875rem"
    fontWeight: 500
  card-title:
    fontFamily: "'Libre Franklin Variable', sans-serif"
    fontSize: "1rem"
    fontWeight: 600
rounded:
  sm: "0.375rem"
  md: "0.5rem"
  lg: "0.625rem"
  xl: "0.875rem"
  2xl: "1.125rem"
  3xl: "1.375rem"
  4xl: "1.625rem"
spacing:
  card-pad: "1rem"
  card-pad-sm: "0.75rem"
  btn-h: "2.5rem"
  btn-h-lg: "3rem"
---

# Design System: Picsou

## 1. Overview

**Creative North Star: "Le Coffre Lumineux"**

Picsou is a strongbox that does not need to look austere. The interface carries real financial data — balances, holdings, net worth — and treats it with the calm seriousness of a private ledger, lit from within rather than bolted shut. The light is the point: the user opens the app to *see where they stand*, and every surface is arranged so the answer arrives in one glance, without flash, without noise.

The system rejects the four traps named in PRODUCT.md. It is not generic fintech flash — no violet gradients, no neon, no flat-design mascots. It is not a cold technical dashboard — the human behind the numbers stays legible. It is not hollow marketing — the numbers are always real and always present. And it is not a traditional banking app — the user's patrimony, not the bank's product catalog, owns the screen. What sits between these rejections is the register: credible without being cold, warm without being childish, composed enough that the data breathes.

Density is earned, never default. A surface earns its whitespace; a figure earns its presence. The palette is restrained — one deep emerald (`#0B6B4F`) carries the brand, pure white and neutral grays carry everything else, and a matching emerald chart ramp renders ordered series. Components are flat by default: depth is conveyed by tonal layering and a hairline border, never by drop shadows. Motion is present where it carries feedback (a press, a sync, a value change) and silent everywhere else.

**Key Characteristics:** restrained palette, flat surfaces with hairline borders, two-family sans typographic hierarchy (Libre Franklin for logo, headings and figures, Hubot Sans for the words around them), calm motion, WCAG AA with AAA on every figure the user came to read.

## 2. Colors: The Vault Palette

One deep emerald, honest neutrals, and a reserved growth ramp for charts. The palette never raises its voice.

### Primary
- **Emerald** (`#0B6B4F`, `oklch(0.471 0.094 166.5)`, foreground `#FFFFFF` `oklch(1 0 0)`): the brand anchor. A deep, composed emerald that carries identity without aggression (6.45:1 on white canvas and card, 5.91:1 on muted tracks). Used on primary actions, active tabs, links, and focus rings (`--ring`). Its rarity is the point — it appears on the small fraction of the screen that *does* something. Brand accents in the coin wordmark and brand collateral include Tranche (`#06452F`), Liseré (`#5FBF98`), and Encre (`#0E1116`).
- **Emerald (dark)** (`#49C89B`, `oklch(0.75 0.13 166)`, foreground Forest `#062A1F` `oklch(0.256 0.046 168.5)`): the dark-mode counterpart, lifted so primary text, tinted badges and progress fills clear WCAG AA on the dark card (7.4:1 as text, 6.0:1 against a muted track). Primary fills take a deep Forest label (7.36:1 at rest, and above 4.5:1 on the translucent `bg-primary/80` hover over the dark canvas). Ink drawn on a member's own avatar colour is white, never `primary-foreground`.

### Neutral
- **Vault Light / Ledger Ink** (`oklch(1 0 0)` background, `oklch(0.145 0 0)` ink): the canvas and its text. True white and near-black, achromatic — no warm drift, no cream. The clarity is deliberate: financial figures read against pure contrast.
- **Card Light** (`oklch(1 0 0)`, dark: `oklch(0.26 0 0)`): the surface for grouped content. Identical to the canvas in light mode (cards read via their hairline border, not a tint shift), one step lifted in dark mode.
- **Quiet Slate** (`oklch(0.45 0 0)`, dark: `oklch(0.72 0 0)`): secondary text. Held at 0.45 lightness specifically so it clears WCAG AA (4.5:1) even on a muted surface — the value was tuned down from the shadcn default for exactly this reason. Critical figures (amounts, balances) use Ledger Ink, never Quiet Slate.
- **Muted Surface** (`oklch(0.97 0 0)`, dark: `oklch(0.32 0 0)`): the resting state for inactive nav items, ghost-button hovers, and muted containers. Achromatic, one breath off the canvas.
- **Soft Secondary** (`oklch(0.967 0.001 286.375)`): a near-neutral with the faintest violet whisper, used for secondary buttons and badges. Close enough to read as neutral, tinted enough to distinguish from Muted.
- **Hairline Border** (`oklch(0.922 0 0)`): the structural line. Borders and inputs share this value; in dark mode it becomes `oklch(1 0 0 / 10%)` — a hair of white, not a gray.

### Tertiary
- **Alert Red** (`oklch(0.577 0.245 27.325)`): destruction and danger. Used sparingly and only where the user must feel a stop signal — delete confirmations, invalid states, loss indicators. Never decorative.
- **Growth Green family** (`chart-1` through `chart-5`, `oklch(0.845→0.432 0.143→0.095 ~165)`): a five-step green ramp reserved for charts and positive-value visualization. Lightened for area fills, deepened for primary series. Hue is held near-constant so the family reads as one gesture; lightness does the differentiation, keeping the palette accessible beyond hue alone. Dark mode shifts `chart-2`…`chart-5` one emerald step lighter (`0.845→0.508`) so the darkest series still clears 3:1 against the dark card, and the net-worth area wash drops to `--chart-area-opacity: 0.08` so lines drawn over it keep that 3:1.
- **Slice ramp** (`--slice-1..10`): the same green stretched to ten steps for the slices of one breakdown (donut, treemap, proportional bar), deepest on the largest slice and lightest first on dark, with the remainder in grey. Names carry each slice's identity; the ramp carries its rank. It jumps between the fourth and fifth steps so a label on a tile keeps 4.5:1, white on the four deepest and Forest ink on the six palest (`sliceInk()`), and it is never cycled: past ten, slices share the palest step (`sliceColor()`).

### Named Rules
**The One Voice Rule.** Emerald (`#0B6B4F` light / `#49C89B` dark) is the only saturated color permitted on interactive chrome — no blue, indigo, sky, cyan, yellow, or amber chrome. It appears on ≤10% of any given screen. Its rarity is what makes it read as confidence rather than decoration.

**The Green Is For Growth Rule.** Outside `primary` interactive chrome, the Growth Green chart ramp (`--chart-1..5`) and signed-movement emerald (`text-emerald-700`, `oklch(0.508 0.118 165.612)`, 5.37:1 on light card / 4.92:1 on light muted; `dark:text-emerald-400`, `oklch(0.765 0.177 163.223)`, 9.27:1 on dark card) are reserved for charts and positive financial movement: signed variations and flows that would turn Alert Red when negative (net cashflow, upcoming net, P&L, gains/losses, period changes) and incoming transaction inflows, paired with Alert Red (`text-destructive`, 4.76:1 light / 6.19:1 dark) for negative variations and neutral Ledger Ink for zero — always through the shared `signedAmountClass` helper or `<CurrencyDisplay colorBySign />`. Never tint unsigned amounts or static surfaces green.

**The Critical Ink Rule.** Unsigned amounts, balances, totals, wealth headlines, ceilings, targets, and alerts — any absolute figure the user came to read — render in Ledger Ink (`oklch(0.145 0 0)`), never in Quiet Slate and never tinted green. Quiet Slate is for supporting prose only. This is how the system meets AAA on critical content while keeping Growth Green and Alert Red strictly scoped to signed movement.

## 3. Typography

**Heading, Logo & Figure Font:** Libre Franklin Variable (`'Libre Franklin Variable', sans-serif`, `--font-heading`, `@fontsource-variable/libre-franklin`)
**Body & UI Font:** Picsou Text (`'Picsou Text', 'Hubot Sans Variable', sans-serif`, `--font-sans` and `--font-mono`): Hubot Sans Variable (`@fontsource-variable/hubot-sans`) for letters, with Libre Franklin's figures

Both families are licensed under the SIL Open Font License and bundled locally with the application — never loaded from Google Fonts or any external CDN.

**Character:** Two complementary sans-serif variable faces. **Libre Franklin** anchors the brand wordmark and every title (`h1`–`h3`, `PageHeader`, `CardTitle` / `cn-card-title`, `DialogTitle`, `SheetTitle`, and section headings) with calm editorial authority and restrained negative tracking (`-0.015em` on headings, `-0.01em` on card titles). **Hubot Sans** carries the words — prose, dense financial tables, buttons, inputs, chart axes — and stays open and legible at `text-sm` (`0.875rem`).

**Picsou Text** is the text face the app actually sets: Hubot Sans for letters, Libre Franklin for the figures (`0`–`9`), `%`, `+`, `−` and `€`, joined by two `@font-face` rules with a `unicode-range` in `frontend/src/index.css`. Hubot Sans slashes every zero, in all of its features and stylistic sets, and a slashed zero in an amount reads as a struck figure; Libre Franklin's figures are plain, with tabular forms (`tabular-nums`). Both rules reuse the files the `@fontsource` packages already bundle. Hierarchy comes from weight and size across these two faces; a third family is never introduced.

### Hierarchy
- **Display** (Picsou Text 700, page scale via clamp, 1.1, `tabular-nums`): reserved for the single most prominent figure on a screen — a net-worth headline, a dashboard total. Never more than one per view.
- **Headline** (Libre Franklin 700, ~1.5–1.875rem, 1.2, `-0.015em`): page and section titles via `PageHeader` and `h1`–`h3`. Sets the frame for what the user is looking at.
- **Card Title** (Libre Franklin 600, 1rem, `-0.01em`): the `cn-card-title` / `CardTitle` utility — compact, semibold, confident. Card headers do not shout; they label.
- **Body** (Picsou Text 400, 0.875rem, 1.6 / `text-sm/relaxed`): the default reading size. Tables, descriptions, transaction rows. Line height relaxed enough for scanning.
- **Label** (Picsou Text 500, 0.875rem): button text, nav labels, form labels. Medium weight to read as an affordance without bulk.

### Named Rules
**The Two-Family Rule.** Exactly two bundled typefaces: Libre Franklin for the logo, headings and figures (`--font-heading`, and the figures of Picsou Text), Hubot Sans for everything else (`--font-sans`, `--font-mono`, through Picsou Text). Hierarchy is built from weight and size, never from a third typeface, and no font is ever fetched from a remote CDN. There is no exception: the setup wizard's greeting (`HelloGreeting.tsx`) is set in Libre Franklin too.

**The Small-Bold Rule.** Card titles stay compact at 1rem / 600 weight (`cn-card-title`). Resist the urge to enlarge them. The grid of confident small labels is what makes the dashboard scannable; oversized titles fragment the rhythm.

## 4. Elevation

Picsou is flat by default. Depth is conveyed by **tonal layering** and a **hairline border**, not by drop shadows. This is the doctrine: shadows are reserved for elements that physically detach from the surface — floating dialogs, sheets, dropdown menus, popovers — and even there they stay soft and diffuse. A card at rest has no shadow; it has a 1px border (`border border-border/60`) that defines its edge against the canvas.

In dark mode the same logic holds, on a dark grey rather than black: the canvas sits at `oklch(0.22)`, and each surface nearer the eye is one tonal step lighter — card `oklch(0.26)`, popover `oklch(0.29)`, muted fills `oklch(0.32)` — so a card never sinks below the page and a track still shows on a card. The border becomes a hair of white at 10% opacity (the dark `--border` token), and the ink is a soft white (`oklch(0.93)`): pure white on grey glares. Near-black canvases (`oklch(0.145)`) were tried and read as a hole with the cards lost in it.

### Named Rules
**The Flat-By-Default Rule.** Surfaces are flat at rest. A hairline border or a tonal step separates them from the canvas. Shadows appear only on elements that float above the page (dialogs, sheets, popovers) — never on cards, inputs, or buttons in their resting state.

**The No-Glow Rule.** No colored glows, no neon drop shadows, no `box-shadow` used as decoration. A shadow that exists is structural: it tells the user "this floats." If it does not tell them that, it does not exist.

## 5. Components

### Buttons, Badges, Cards, Inputs
Shape, sizing and variants are defined in `frontend/src/components/ui/{button,badge,card,input}.tsx`. The design intent:
- **Radius ladder:** controls (buttons, inputs) are `rounded-lg`, badges `rounded-md`, cards one step rounder at `rounded-xl`. Cards sit rounder than the controls they hold.
- **Primary** is Emerald with a settled hover (80% opacity), never flashy. Secondary, outline and ghost share the same height, radius and motion as Primary.
- **Press feedback** is a subtle 4% scale, the "posé et vivant" gesture. Buttons that open a popover do not scale, since the click opens rather than commits.
- **Destructive** is a tinted red (`bg-destructive/10`), not a solid red: the danger is legible without shouting.
- **Cards** are flat: a hairline `border border-border/60` defines the edge, no shadow at rest. Titles use `cn-card-title` per the Small-Bold Rule.
- **Inputs** use a faint `bg-input/20` tint, and placeholders are faded (`placeholder:text-muted-foreground/45`) so they never masquerade as prefilled values. Invalid state rings Alert Red.
- **Focus** is the global focus-visible ring in `frontend/src/index.css`.

### Modals, Popovers & Controls
- **Modals (`DialogContent`):** single-column grid (`grid-cols-1 *:min-w-0`), viewport-bounded (`max-h-[calc(100dvh-2rem)] sm:max-h-[calc(100dvh-3rem)]`), scrolling vertically inside (`overflow-y-auto overflow-x-hidden overscroll-contain`).
- **Selects & Disclosures:** always Radix `Select` / `NativeSelect` and custom Phosphor `CaretDown` disclosure buttons — never OS-native `<select>` or `<details>` elements.
- **Empty states:** framed inside a `Card` with compact `py-8` padding and no duplicate primary CTA when the page header already provides one.
- **Progress bars:** unified `h-2 w-full rounded-full bg-muted` pill track (`Progress` default) across goals, envelopes, loans, liabilities, budget breakdown, and analysis panels. Only fixed viewport top-edge setup bars use `h-1 rounded-none`.
- **Z-index tiers & popover containers:** `MobileBottomNav`, the phone tab bar (`z-40`) < `Dialog`/`Sheet` (`z-50`) < `DropdownMenu`/`Select` (`z-[60]`, `rounded-xl`, `collisionPadding={16}`) < `Tooltip` (`z-[70]`, `collisionPadding={12}`).

### Navigation
- **Frame:** Astryx `AppShell` (`AppLayout`). From 1024 px, a full-height side menu (Astryx `SideNav`): the Picsou coin wordmark at top, Home, Accounts, Budget, Goals and Analysis, then a "Household" group (Family, Settings), and at the bottom the release card above the account row (account menu: profile switcher for admins, Sync, Administration, Sign out) and the privacy eye.
- **Below 1024 px (phones and tablets):** a top bar with the wordmark and the privacy eye, and a fixed `z-40` tab bar: Home, Accounts, Budget and Goals with their visible names, then More, which opens the same menu as a drawer. See `docs/features/sidebar-navigation.md`.
- **Tab bars:** unified bordered segmented bar (`rounded-lg border border-border/60 bg-background/80 p-1`) with solid `bg-primary text-primary-foreground` active pill. Tabs are text-only across every section (no leading icons). When categories exceed 5 active items, overflow and empty categories collapse into a right-aligned custom "More" dropdown.
- **Sub-page back control:** every non-top-level sub-page renders a quiet `BackLink` (`frontend/src/components/shared/BackLink.tsx`) at the top-left of `PageHeader`, separate from right-hand actions, in every state (loading, error, not found). Top-level destinations and peer tabs omit it. The target is the explicit logical parent, never a blind `history.back()`; the validated `location.state.from` override is in `frontend/src/lib/back-navigation.ts`.

### Icons (Phosphor Icons, macOS restraint)
- **Library & weights:** `@phosphor-icons/react` exclusively (`weight="regular"` globally via `IconContext.Provider`), switching to `weight="fill"` on the active primary navigation destination (`AppSidebar`, `MobileBottomNav`) for macOS/iOS SF Symbols clarity.
- **Where icons belong:** primary navigation (`AppSidebar`, `MobileBottomNav`), command dropdown menus (`DropdownMenuItem` for actions, not plain value pickers), icon-only utility buttons (close, password/privacy eye, copy, search, `⋯`, back arrow, external link, primary `+` CTA), functional status indicators (loading spinners, sync/setup success/error/warning), centered `EmptyState` glyphs, and bank/provider logos.
- **Where icons do not belong:** horizontal tab bars (`TabsTrigger` and section nav bars), card titles (`CardTitle`), modal titles (`DialogTitle`), section headings (`h1`–`h3`), KPI card labels, and decorative onboarding header icons. Enforced in CI via `design-guardrails.test.ts`.

### Charts
- **Series colors:** the Growth Green family, lightened for fills, deepened for primary lines.
- **Curves:** smooth, dot-free curves at rest (`dot={false}` required on every Recharts `<Area>` and `<Line>` series; use `activeDot` on hover only). Enforced in CI via `design-guardrails.test.ts`.
- **Grid:** hairline, low-contrast — the data owns the chart, the grid only orients.
- **Tooltips:** inverted surface (`bg-foreground text-background`), `rounded-md`, no shadow.

### Named Rules
**The One Fact a Line Rule.** Different figures never share a line. A card's facts are a table (`FactTable` / `FactRow` in `components/shared/FactTable.tsx`): the label at the start, the figure at the end, one row each between hairlines, on a phone and on a wide screen alike. Three facts side by side, or five tiles in a row, read as one run of numbers; a column of rows reads down and compares at a glance. A sentence that carries figures ("you will have X left on D, once Y") becomes rows too. A wide card may set the table beside its headline figure, never its rows side by side.

**The Info Icon Rule.** An explanation — how a figure is computed, what it leaves out, what an action does — sits behind a small info icon (Astryx `InfoTip`) beside the label it explains, not as a paragraph under it. What stays in view is what the member acts on or must notice: a state, an empty list's next step, an error, a delay. Inside a clickable row, the icon goes at the row's end, never inside the row's own button.

## 6. Do's and Don'ts

### Do:
- **Do** keep Emerald (`#0B6B4F` light / `#49C89B` dark) to ≤10% of any screen. It marks interactive identity and nothing else.
- **Do** render every amount, balance, and alert in Ledger Ink (`oklch(0.145 0 0)`). Critical figures meet AAA this way.
- **Do** use the Growth Green family *only* in charts and for positive financial movement.
- **Do** keep cards flat at rest — a hairline border (`border border-border/60`) defines the edge, no shadow.
- **Do** reserve shadows for elements that physically float (dialogs, sheets, popovers), and keep them soft and diffuse.
- **Do** use only the two bundled typefaces — Libre Franklin Variable for the logo, headings and figures, Hubot Sans Variable for everything else — and build hierarchy from weight and size.
- **Do** respect `prefers-reduced-motion` — it is enforced globally in the base stylesheet, and feature motion must work inside that net.
- **Do** make charts distinguishable beyond hue: the Growth Green ramp steps lightness, never relying on hue alone.
- **Do** write descriptions, hints, banners and form help text at `text-sm`. Keep `text-xs` for compact metadata: dates, counters, badges, table column headers.
- **Do** keep icons in neutral containers neutral (`bg-muted text-foreground` or `text-muted-foreground`), never a saturated box inside a saturated card.
- **Do** put every data `<table>` in an `overflow-x-auto` (or `overflow-auto`) wrapper, so a narrow viewport scrolls the table, not the page.
- **Do** lay settings and management rows out as full-width cards: label on the left, compact control on the right. Save a single-field preference (cycle start day, a toggle) on selection, with no floating Save button.
- **Do** write French copy in sentence case, with `et` instead of `&` and complete natural labels. `fr.json` is also checked for em dashes, arrows and the "IA" abbreviation.
- **Do** keep the word "star" in the GitHub star label of every locale (`Laisser une star sur GitHub`, `Star on GitHub`, `Star auf GitHub geben`, `Dar una star en GitHub`).

### Don't:
- **Don't** use violet gradients, neon accents, or flat-design illustrations — Picsou is not generic fintech flash.
- **Don't** make the interface look like Datadog, Grafana, or a generic analytics tool — cold technical dashboards forget the human behind the numbers.
- **Don't** ship big animated numbers, testimonials, or reassurance without real data — Picsou is not hollow fintech marketing.
- **Don't** prioritize a product catalog over the user's patrimony — Picsou is not a traditional banking app.
- **Don't** use colored drop shadows or glows as decoration. A shadow that does not say "this floats" does not exist.
- **Don't** use `border-left` or `border-right` greater than 1px as a colored stripe accent. Full borders or background tints only.
- **Don't** apply `background-clip: text` with a gradient. Emphasis comes from weight or size, never from gradient text.
- **Don't** introduce a third typeface or load fonts from an external CDN. Libre Franklin for headings, logo and figures, Hubot Sans for everything else — weights and sizes carry the rest of the hierarchy.
- **Don't** use yellow or amber UI chrome (banners, badges, alerts, cards, buttons) or bare `variant="link"` buttons.
- **Don't** ship OS-native `<select>` popups, native `<details>` triangles, unframed full-height `EmptyState` voids, or permanent validation hints when a form is already valid.
- **Don't** add clutter text: subtitles that repeat the card or dialog title, or filler disclaimers at the bottom of cards.
- **Don't** enlarge card titles past 1rem. The grid of confident small labels is what makes the dashboard scannable.
- **Don't** put Quiet Slate on critical figures. It is for supporting prose only.
