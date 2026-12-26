import { useState, type CSSProperties, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useReducedMotion } from '@/hooks/use-reduced-motion'
import { Confetti } from './Confetti'

/**
 * One present: a click lifts its lid and lets a burst of confetti out, the next one shuts it. The
 * hit area reaches past the drawing, small on a phone, on the sides where its neighbour is not:
 * down into the card's padding more than up, where the sync button ends 4 px above.
 */
function Gift({ name, viewBox, className, opening, lid, children }: {
  name: string
  viewBox: string
  className: string
  /** Where the confetti leaves from, across the button. */
  opening: string
  lid: ReactNode
  children: ReactNode
}) {
  const [open, setOpen] = useState(false)
  const [burst, setBurst] = useState(false)
  const reducedMotion = useReducedMotion()

  function toggle() {
    setOpen(!open)
    setBurst(!open && !reducedMotion)
  }

  return (
    <button
      type="button"
      aria-label={name}
      aria-pressed={open}
      onClick={toggle}
      className={`picsou-gift relative h-full cursor-pointer rounded-md before:absolute before:-top-1 before:-bottom-3 ${className}`}
      style={{ '--gift-opening': opening } as CSSProperties}
    >
      <svg viewBox={viewBox} className="h-full overflow-visible" aria-hidden>
        {children}
        <g className="picsou-gift-lid">{lid}</g>
      </svg>
      {burst && <Confetti onDone={() => setBurst(false)} />}
    </button>
  )
}

/**
 * Two presents standing in the snow of the wealth card: render them after the snow cap, their own
 * mound covers their base. In the brand's greens: red means a loss or a delay in Picsou.
 *
 * On the wide grid they stand between the title and the period, the only place with room for them
 * above the card, far enough from its end for the header's longest labels (German). Everywhere
 * else that room is 24 px, so they shrink and stand lower in the snow.
 */
export function ChristmasGifts() {
  const { t } = useTranslation()
  return (
    <div
      className="absolute right-5 bottom-full -mb-2 flex h-7 [--confetti-reach:0.42] @min-[65rem]:right-56 @min-[65rem]:-mb-1.5 @min-[65rem]:h-14 @min-[65rem]:[--confetti-reach:1]"
      data-testid="christmas-gifts"
    >
      <Gift
        name={t('christmas.bigGift')}
        viewBox="0 0 49 54"
        opening="57%"
        className="before:right-0 before:-left-4 [--gift-lid:-46deg] [--gift-hinge:left] [--gift-paper:var(--gift-pale)] [--gift-ribbon:var(--gift-deep)]"
        lid={
          <>
            <rect x="8" y="15" width="40" height="9" rx="2" />
            <path className="picsou-gift-ribbon" d="M25 15h6v9h-6z" />
            <path className="picsou-gift-bow" d="M28 15C23 4 13 3 14 9C14.500 13 22 15 28 15C34 15 41.500 13 42 9C43 3 33 4 28 15Z" />
          </>
        }
      >
        <path className="picsou-gift-inside" d="M11 24L14 19H42L45 24Z" />
        <path d="M11 23.500h34v27.500H11z" />
        <path className="picsou-gift-shade" d="M11 23.500h34v3H11z" />
        <path className="picsou-gift-ribbon" d="M25 23.500h6v27.500h-6z" />
      </Gift>
      <Gift
        name={t('christmas.smallGift')}
        viewBox="49 0 35 54"
        opening="42%"
        className="before:-right-4 before:left-0 [--gift-lid:46deg] [--gift-hinge:right] [--gift-paper:var(--gift-deep)] [--gift-ribbon:var(--gift-pale)]"
        lid={
          <>
            <rect x="50" y="26" width="26" height="6.500" rx="1.500" />
            <path className="picsou-gift-ribbon" d="M61 26h4v6.500h-4z" />
            <path className="picsou-gift-bow" d="M63 26C60 19 53 18 53.500 22C54 25 59 26 63 26C67 26 72 25 72.500 22C73 18 66 19 63 26Z" />
          </>
        }
      >
        <path className="picsou-gift-inside" d="M52 32.500L54 29H72L74 32.500Z" />
        <path d="M52 32h22v18H52z" />
        <path className="picsou-gift-shade" d="M52 32h22v2.500H52z" />
        <path className="picsou-gift-ribbon" d="M61 32h4v18h-4z" />
      </Gift>
      <svg viewBox="0 0 84 54" className="pointer-events-none absolute inset-0 h-full" aria-hidden>
        <path
          className="picsou-gift-mound"
          d="M2 51C6 47 12 49 18 47.500C25 46 31 48.500 38 47C45 45.500 52 48 58 46.500C66 45 74 48 82 51C70 55 14 55 2 51Z"
        />
      </svg>
    </div>
  )
}
