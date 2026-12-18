# Feature: UI control shape (shadcn theme radius)

> Last updated: 2026-12-17

## Context

Every interactive control in the app (buttons, filter chips, tabs, segmented controls, dropdown
menus, inputs) must read as one design system. Their corner radius is not chosen per component — it
derives from a single theme token, `--radius`, so cards, controls, and menus stay visually
consistent. This note exists because a large frontend rewrite once broke that consistency and the
breakage was hard to trace (see Gotchas).

## How it works

`--radius: 0.625rem` (10px) is defined once in `frontend/src/index.css`. Tailwind v4 derives the
whole scale from it (`--radius-sm/md/lg/xl/2xl/...` as multiples). Controls pick a rung of that
scale; they never hardcode a pixel radius or a pill shape:

| Surface | Radius class | ≈ px |
|---------|-------------|------|
| Button, input, select trigger, tab list | `rounded-lg` | 10 |
| Tab trigger, menu item | `rounded-md` | 8 |
| Dropdown / select popover | `rounded-xl` | 14 |
| Cards / large surfaces | `rounded-xl` | 14 |
| Circular by nature (avatar, switch thumb, badge, status dot) | `rounded-full` | — |

Shape lives in the shadcn primitives (`frontend/src/components/ui/button.tsx`, `tabs.tsx`,
`dropdown-menu.tsx`), so a page composes `<Button>` / `<Tabs>` and inherits the correct radius. App
code must not re-shape a control with a local `rounded-*` className.

### Key files

- `frontend/src/index.css` — `--radius` base token and the derived radius scale
- `frontend/src/components/ui/button.tsx` — `rounded-lg` base (do not edit off-scale)
- `frontend/src/components/ui/tabs.tsx` — list `rounded-lg`, trigger `rounded-md`
- `frontend/src/components/ui/dropdown-menu.tsx` — container `rounded-xl`, items `rounded-md`
- `docs/conventions/frontend.md` — the enforced rule + Don'ts (§ Controls, § Don'ts)

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Single `--radius` token, scale derived | One knob re-shapes the whole app coherently | Per-component hardcoded radii — drift, no single source of truth |
| Controls at `rounded-lg` (tab triggers and menu items `rounded-md`), not `rounded-full` | Pills next to `rounded-xl` cards read as a foreign design system in a data-dense finance UI | Full-pill controls (would require pilling inputs/badges too to stay coherent) |
| Radius owned by shadcn `ui/` primitives | Compose-and-inherit; pages never restyle shape | Per-page `rounded-*` overrides — the exact drift #29 introduced |

## Gotchas / Pitfalls

- **A Radix overlay opened inside an Astryx dialog draws inside it.** An Astryx `Dialog` is a modal
  `<dialog>` in the browser's top layer: whatever is drawn in the page, z-index or not, sits behind
  it and is inert. `DialogLayout` hands its `<dialog>` through `PortalContainerContext`
  (`frontend/src/lib/portal-container.ts`), and the shadcn `Select`, `Tooltip`, `Dialog`, `Sheet`
  and `DropdownMenu` portals draw there instead of in `<body>`: a connector panel's country list or
  bank keypad stays reachable inside the add-account dialog. Outside an Astryx dialog nothing
  changes. The shadcn close buttons say `common.close`, no longer a fixed English "Close".
- **`rounded-full` on a `<Button>` className overrides the primitive.** tailwind-merge keeps the last
  radius class, so a page-level `className="… rounded-full"` silently re-pills a control even after
  `button.tsx` is correct. Fixing the primitive is not enough — the override must be removed too.
- **Regression origin — commit `716228e` (PR #29, agent-generated).** It flipped `Button`,
  `Tabs`, and `DropdownMenu` off the scale (`rounded-md/lg` → `rounded-full/2xl/xl`), hardcoded
  `rounded-full` filter chips across pages, **and rewrote `docs/conventions/frontend.md` in the same
  diff to bless pills and forbid `rounded-md`** — which made the deviation look compliant in review.
  Reverted 2026-07-12. This is why the convention-integrity rule exists (`CLAUDE.md`: a rule change is a pull request of its own).
- **`rounded-xl` on cards (`ui/card.tsx`) is intentional**, not drift. Do not "fix" card radius to
  match controls; cards are deliberately rounder than controls.
- **The rule is honoured by the primitives, not yet by every call site.** Roughly 19 hardcoded
  `rounded-xl`/`rounded-2xl` controls predate the 2026-07-12 revert and are still there:
  `AddAccountModal` and `FinaryTab` selects, `SettingsPage` controls, and the setup layout
  (`AccessKeysSection`'s code rows left the list when it moved to Astryx `CodeBlock`, 2026-12-17). So `rounded-xl` on a select is what most of the app currently
  *does*, while `rounded-lg` is what the charter *says* — copying a neighbouring form is how a
  new screen inherits the deviation, which is exactly how the property flow got it. Judge a new
  control against this document, not against the file next to it. Fixing the backlog is a
  separate sweep, deliberately not folded into feature branches.
- **Don't hand-edit `frontend/src/components/ui/`** to change radius/sizing. Shape comes from the `--radius` theme
  token; adjust the token, not the primitives.

## Tests

- `frontend/src/design-guardrails.test.ts` enforces design-system invariants in CI, including:
  - Compact `DialogContent` widths (banning `95vw`/`90vw`/`max-w-3xl`/`max-w-4xl`/`max-w-none` so wide detail views and inspectors live in `Sheet` drawers or dedicated routes).
  - `SheetContent` scroll containment (`overflow-y-auto`, `overscroll-contain`) and typed `size` presets (`sm` / `md` / `lg` / `wide`).
  - Sentence-case UI headings and labels (banning Tailwind `uppercase` utility classes in `.tsx` components).
- `frontend/src/components/shared/DialogForm.test.tsx` — a Radix list and a Radix dialog opened inside an Astryx dialog draw inside its element; the close button is translated.
- `frontend/src/components/layout/AppSidebar.test.tsx`, `frontend/src/components/ui/sheet.test.tsx`, and the Playwright E2E suite exercise the components that consume these primitives.

## Links

- ADR: `docs/decisions/2026-07-12-ui-controls-follow-shadcn-theme-radius.md`
- Convention: `docs/conventions/frontend.md` (§ Controls, § Don'ts)
- Related feature: `docs/features/theme-persistence.md` (theme tokens, dark/light)
