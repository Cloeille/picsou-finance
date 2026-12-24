import { useId } from 'react'

const OUTLINE =
  'M2 25C1 16 6 11 15 10C28 8.500 38 9.500 52 8C74 5.500 92 3 118 4C146 5 158 9 184 9C212 9 226 6 252 5.500C286 5 302 8.500 330 8C356 7.500 372 3.500 402 3C436 2.500 452 7 480 7.500C506 8 522 5.500 546 6.500C566 7 578 9 586 10.500C595 12 599 17 598 25C597.500 29 592 29 588 26C580 21 570 19 556 20C540 21 534 27 520 27C506 27 500 20 482 19C458 18 446 20 430 23C414 26 404 24 390 20C370 17 346 18 326 19C310 20 304 29 290 29C276 29 272 21 254 19.500C230 18 214 18 196 20C178 22 168 25 152 23C134 20 116 18 96 19C80 20 74 26 60 26C46 26 40 20 26 20C16 20 13 27 8 28.500C4 29.500 2 28 2 25Z'

/** Flecks of shade in the snow, so a white band reads as snow rather than as a shape. */
const GRAIN =
  'M27 11.5h.6M31 17.5h.6M37 17.5h.6M46 16h.6M52 13h.6M64 11.5h.6M69 16h.6M80 11.5h.6M87 17.5h.6M92 11.5h.6M96 16h.6M103 16h.6M108 11.5h.6M118 11.5h.6M126 16h.6M136 13h.6M150 16h.6M161 11.5h.6M177 17.5h.6M189 14.5h.6M197 17.5h.6M203 13h.6M210 13h.6M216 17.5h.6M223 17.5h.6M229 17.5h.6M234 13h.6M251 17.5h.6M255 14.5h.6M263 17.5h.6M268 11.5h.6M276 14.5h.6M292 17.5h.6M300 16h.6M311 11.5h.6M327 11.5h.6M334 14.5h.6M342 13h.6M350 16h.6M360 11.5h.6M376 11.5h.6M386 13h.6M393 14.5h.6M400 16h.6M407 16h.6M411 11.5h.6M421 16h.6M445 11.5h.6M473 14.5h.6M479 17.5h.6M492 16h.6M502 14.5h.6M511 17.5h.6M518 14.5h.6M527 11.5h.6M536 17.5h.6M540 14.5h.6M548 13h.6M567 11.5h.6M580 11.5h.6'

/**
 * Snow settled on the top edge of the card its `relative` parent holds. It hangs a few pixels
 * over the card's edge, inside the card's padding, and stretches to any width: the outline has
 * no detail that a stretch would spoil.
 */
export function SnowCap() {
  const id = useId()
  return (
    <svg
      viewBox="0 0 600 32"
      preserveAspectRatio="none"
      className="pointer-events-none absolute inset-x-0 -top-[15px] h-8 w-full"
      aria-hidden
      data-testid="snow-cap"
    >
      <defs>
        <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0.45" className="picsou-snow-top" />
          <stop offset="1" className="picsou-snow-bottom" />
        </linearGradient>
      </defs>
      <path fill={`url(#${id})`} d={OUTLINE} />
      <path className="picsou-snow-grain" d={GRAIN} />
    </svg>
  )
}
