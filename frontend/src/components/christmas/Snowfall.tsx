import type { CSSProperties } from 'react'

/**
 * Three scatters of flakes on a 300 px square, in two sizes: each flake is a stroke about 1 px
 * long whose round cap makes the dot, slightly longer than wide like a real fleck.
 */
const SCATTERS = [
  {
    small: 'M204 101l0.6 0.9M119 93l1 0.6M54 85l1.4 0.3M153 14l1 0.6M233 247l0.8 -1M67 22l0.6 0.9M272 94l1.6 -0.5',
    large: 'M163 263l0.8 -1M88 175l0.3 1.2M285 195l1.4 0.3M169 181l1.4 0.3',
  },
  {
    small: 'M148 109l1.6 -0.5M55 261l1 0.6M86 81l0.6 0.9M174 253l0.6 0.9M251 266l0.3 1.2M77 141l0.3 1.2M125 208l0.6 0.9',
    large: 'M214 42l0.3 1.2M248 193l1.4 0.3M27 49l1.4 0.3M16 142l0.3 1.2',
  },
  {
    small: 'M203 198l1.4 0.3M171 12l0.3 1.2M254 244l1 0.6M42 94l0.8 -1M126 72l0.8 -1M279 117l0.3 1.2M236 76l1.6 -0.5',
    large: 'M20 258l1.6 -0.5M138 240l0.3 1.2M75 233l1.6 -0.5M165 129l1.4 0.3',
  },
]

/**
 * The squares that fall. `left` is a share of the window, `size` in px sets the depth: a far
 * square is small, slow and pale. `phase` is where in its fall it starts, so the sky is already
 * full on arrival. A phone shows the first six; the rest fill a wider window.
 */
const DRIFTS = [
  { scatter: 0, left: -6, size: 300, fall: 21, phase: 0.05, sway: 16 },
  { scatter: 1, left: 34, size: 230, fall: 30, phase: 0.42, sway: -12 },
  { scatter: 2, left: 8, size: 300, fall: 23, phase: 0.55, sway: 14 },
  { scatter: 0, left: 58, size: 300, fall: 20, phase: 0.78, sway: -16 },
  { scatter: 1, left: 72, size: 230, fall: 29, phase: 0.14, sway: 12 },
  { scatter: 2, left: 46, size: 360, fall: 17, phase: 0.28, sway: 18 },
  { scatter: 1, left: 20, size: 300, fall: 22, phase: 0.83, sway: -14 },
  { scatter: 0, left: 82, size: 360, fall: 18, phase: 0.5, sway: -18 },
  { scatter: 2, left: 64, size: 230, fall: 31, phase: 0.64, sway: 10 },
  { scatter: 0, left: 24, size: 360, fall: 16, phase: 0.12, sway: 18 },
  { scatter: 1, left: -2, size: 230, fall: 28, phase: 0.72, sway: -10 },
  { scatter: 2, left: 88, size: 300, fall: 22, phase: 0.93, sway: 15 },
  { scatter: 1, left: 50, size: 300, fall: 24, phase: 0.02, sway: -15 },
  { scatter: 0, left: 12, size: 230, fall: 32, phase: 0.31, sway: 11 },
]
const PHONE_DRIFTS = 6

/**
 * Snow falling behind the page. Only `transform` and `translate` move, on fourteen small layers,
 * so the compositor draws every frame alone: no script runs, nothing is laid out or painted
 * again, and a busy page and its snow do not slow each other (docs/features/christmas-mode.md).
 * A `div` moves, never the `svg` in it: Chromium animates `translate` on an SVG element on the
 * main thread, with a style recalculation for every frame.
 * It stays behind the cards: a pale dot crossing an amount could read as a separator.
 */
export function Snowfall() {
  return (
    <div className="picsou-snowfall" aria-hidden data-testid="snowfall">
      {DRIFTS.map((drift, index) => (
        <div
          key={index}
          className={index < PHONE_DRIFTS ? undefined : 'max-md:hidden'}
          style={{
            left: `${drift.left}%`,
            width: drift.size,
            height: drift.size,
            opacity: drift.size < 300 ? 0.65 : 1,
            '--snow-fall': `${drift.fall}s`,
            '--snow-delay': `${-drift.fall * drift.phase}s`,
            '--snow-sway': `${drift.sway}px`,
          } as CSSProperties}
        >
          <svg viewBox="0 0 300 300" className="size-full">
            <path d={SCATTERS[drift.scatter].small} strokeWidth={3} />
            <path d={SCATTERS[drift.scatter].large} strokeWidth={4.5} />
          </svg>
        </div>
      ))}
    </div>
  )
}
