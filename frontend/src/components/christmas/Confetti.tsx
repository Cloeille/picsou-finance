import type { CSSProperties } from 'react'

/** Each piece: how far it drifts, rises, then falls below its start (px), its spin (deg), its tone. */
const PIECES = [
  [-83, 28, 78, -730, 'deep'],
  [-76, 26, 69, -357, 'pale'],
  [-70, 21, 53, -593, 'snow'],
  [-63, 42, 54, -744, 'bright'],
  [-49, 20, 78, -616, 'deep'],
  [-43, 35, 30, -407, 'pale'],
  [-33, 49, 40, -448, 'snow'],
  [-30, 24, 83, -393, 'bright'],
  [-15, 41, 88, 452, 'deep'],
  [-18, 43, 86, 333, 'pale'],
  [-6, 25, 65, 333, 'snow'],
  [2, 37, 59, 394, 'bright'],
  [12, 47, 33, -683, 'deep'],
  [18, 37, 63, 487, 'pale'],
  [27, 45, 57, -619, 'snow'],
  [41, 25, 75, 476, 'bright'],
  [44, 27, 45, 355, 'deep'],
  [53, 22, 52, 318, 'pale'],
  [59, 33, 43, 375, 'snow'],
  [66, 43, 63, 651, 'bright'],
  [74, 32, 35, -669, 'deep'],
  [84, 35, 40, -341, 'pale'],
] as const

const TONES = {
  deep: 'bg-[var(--gift-deep)]',
  pale: 'bg-[var(--gift-pale)]',
  snow: 'bg-[var(--snow-flake)]',
  bright: 'bg-primary',
}

/**
 * One burst out of an open present, moved by the compositor alone (`transform`, `translate`,
 * `opacity`), then taken off the page: the fade of the whole burst is its clock.
 *
 * The rise stops short of the window's top edge, about 65 px above the presents on a wide screen.
 * `--confetti-reach` narrows the burst where they stand near the page's side, which would
 * otherwise scroll sideways while the pieces fly.
 */
export function Confetti({ onDone }: { onDone: () => void }) {
  return (
    <span
      className="picsou-confetti"
      aria-hidden
      data-testid="confetti"
      onAnimationEnd={(event) => {
        if (event.target === event.currentTarget) onDone()
      }}
    >
      {PIECES.map(([drift, rise, fall, spin, tone]) => (
        <span
          key={drift}
          className={TONES[tone]}
          style={{
            '--confetti-drift': `${drift}px`,
            '--confetti-rise': `${-rise}px`,
            '--confetti-fall': `${fall}px`,
            '--confetti-spin': `${spin}deg`,
          } as CSSProperties}
        />
      ))}
    </span>
  )
}
