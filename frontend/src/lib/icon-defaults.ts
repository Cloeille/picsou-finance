import type { IconProps } from '@phosphor-icons/react'

/**
 * Defaults for every Phosphor icon. Unlike lucide-react, Phosphor does not hide its SVGs
 * from assistive technology, so a decorative glyph would be announced. An icon that is the
 * only label of a control still gets its name from the control's `aria-label`; an icon that
 * must be announced on its own passes `aria-hidden={false}` and `alt`.
 *
 * The size restates Phosphor's own default: a context value replaces Phosphor's defaults
 * rather than merging with them, so without it a glyph given no size of its own drew no width
 * and filled its box (a 32 px circle drew a 32 px icon). With it, such a glyph follows its text.
 */
export const ICON_DEFAULTS: IconProps = { size: '1em', weight: 'regular', 'aria-hidden': true }
