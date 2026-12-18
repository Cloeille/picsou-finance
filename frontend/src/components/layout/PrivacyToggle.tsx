import { useTranslation } from 'react-i18next'
import { Icon } from '@astryxdesign/core/Icon'
import { IconButton } from '@astryxdesign/core/IconButton'
import { Eye, EyeSlash } from '@phosphor-icons/react'
import { useAppStore } from '@/stores/app-store'

const isApple = () => /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent)

/**
 * The privacy eye, always in the frame: hiding amounts is what someone does on a train or before
 * sharing a screen, so it takes one click, not a trip to Settings. The choice is stored on this
 * device (app-store persists it), so a reload never reveals the amounts. The label says what a
 * click does and the glyph what the page shows now, so it carries no `aria-pressed`: a label that
 * changes and a pressed state would announce the state twice, inverted.
 */
export function PrivacyToggle() {
  const { t } = useTranslation()
  const hidden = useAppStore((s) => s.hideAmounts)
  const toggle = useAppStore((s) => s.toggleHideAmounts)
  const label = t(hidden ? 'nav.showAmounts' : 'nav.hideAmounts')
  const shortcut = isApple() ? '⌥⇧H' : t('nav.privacyShortcut')
  return (
    <IconButton
      label={label}
      tooltip={`${label} (${shortcut})`}
      icon={<Icon icon={hidden ? EyeSlash : Eye} />}
      variant="ghost"
      onClick={toggle}
      aria-keyshortcuts="Alt+Shift+H"
      className="picsou-touch-hit shrink-0"
    />
  )
}
