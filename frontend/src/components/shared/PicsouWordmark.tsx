import wordmarkSvg from '@/assets/picsou-wordmark.svg?raw'
import { cn } from '@/lib/utils'

interface PicsouWordmarkProps {
  className?: string
}

/**
 * Brand wordmark rendered inline from `picsou-wordmark.svg` so the letter paths
 * (`fill="currentColor"`) follow light and dark themes via `text-foreground` while
 * keeping the emerald coin intact. The SVG carries `role="img"` and `aria-label="Picsou"`
 * with `viewBox="238 76 428 116"`.
 */
export function PicsouWordmark({ className }: PicsouWordmarkProps) {
  return (
    <span
      className={cn(
        'inline-block shrink-0 aspect-[428/116] text-foreground select-none [&_svg]:block [&_svg]:size-full',
        className,
      )}
      dangerouslySetInnerHTML={{ __html: wordmarkSvg }}
    />
  )
}
