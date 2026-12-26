import { useState, type ReactNode } from 'react'
import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar'
import { useDarkTheme } from '@/hooks/use-dark-theme'
import { lineCodeOrName } from '@/lib/line-code'
import { bundledHoldingLogoUrl } from '@/lib/provider-logos'
import { cn, deriveMonogram } from '@/lib/utils'

/**
 * A holding's mark, sized to sit in a table's first column beside its ticker.
 *
 * Wraps the same `Avatar` primitive the account cards use, so a broken or absent image degrades
 * to the fallback instead of a torn-image glyph. A crypto mark is a CoinGecko URL; a share or
 * fund mark is Picsou's own `/api/instrument-logos` endpoint, see `docs/features/holding-logos.md`.
 *
 * Four details are deliberate:
 *
 * - The image is sized to the same box as the fallback rather than overflowing it. Coin logos are
 *   circular PNGs with transparent margins, so `object-contain` inside a fixed square keeps the
 *   mark from being cropped at the edges on a table row that is taller than the mark.
 * - The fallback is the **name's** initials, not the ticker. Every caller already renders the ticker
 *   as text in the same row or header, so a ticker fallback would print it twice — and that is
 *   not a cosmetic detail: `PositionsByProduct.test.tsx` asserts one `BTC` per product group, and a
 *   duplicate is a real signal that the layout is wrong. Initials read as a mark where an empty disc
 *   read as a missing image. A holding without a name (an exchange coin line), or whose name is only
 *   its ticker (a nameless dividend), keeps the empty disc, since its only initials would be the
 *   ticker's. Either way the column width stays stable.
 * - The `onError` reset is what makes a *transient* failure recoverable: Radix keeps the image
 *   mounted after a load error, so without flipping back to "no image" a single failed request
 *   would leave the mark blank for that holding. Remounting on the next URL change also picks up
 *   a corrected URL.
 * - `logoUrlDark` is used under the dark palette when the source drew a separate mark for it. A
 *   black logo (Apple's) on the light variant would otherwise vanish against a dark table.
 * - A holding the backend has no mark for may still get a bundled one from its ticker prefix
 *   (`bundledHoldingLogoUrl`): a CORUM Life fund line shows CORUM's mark instead of initials.
 * - A caller may pass its own `fallback`: the accounts page's positions card draws the kind of
 *   asset, as its account rows do, where two-letter initials told Amazon from Apple ("AI") badly.
 */
export function HoldingLogo({
  logoUrl,
  logoUrlDark,
  ticker,
  name,
  className,
  fallback,
}: {
  logoUrl: string | null | undefined
  logoUrlDark?: string | null
  /** The image's accessible name (the name for an unlisted line), read whether or not the mark loads. */
  ticker: string
  /** The holding's name, whose initials stand in for a missing mark. Blank, or equal to the ticker, the disc stays empty. */
  name?: string | null
  className?: string
  /** What stands in for a missing mark, in place of the name's initials. */
  fallback?: ReactNode
}) {
  const dark = useDarkTheme()
  const url = (dark && logoUrlDark) || logoUrl || bundledHoldingLogoUrl(ticker, name)
  // Keyed on the URL: changing it remounts the image, so a previously failed one is retried.
  const [failedUrl, setFailedUrl] = useState<string | null>(null)
  const src = url && url !== failedUrl ? url : null
  // The dividend API substitutes the ticker for a missing name.
  const label = name?.trim()
  const monogram = label && label.toLowerCase() !== ticker.toLowerCase() ? deriveMonogram(label) : ''

  return (
    <Avatar className={cn('size-6 shrink-0', className)}>
      {src && (
        <AvatarImage
          key={src}
          src={src}
          alt={lineCodeOrName(ticker, name)}
          className="object-contain"
          onError={() => setFailedUrl(src)}
        />
      )}
      <AvatarFallback aria-hidden className="bg-muted text-[0.6rem] font-semibold">
        {fallback ?? monogram}
      </AvatarFallback>
    </Avatar>
  )
}
