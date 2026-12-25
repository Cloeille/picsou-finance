import { useTranslation } from 'react-i18next'
import { Icon } from '@astryxdesign/core/Icon'
import { ToggleButton } from '@astryxdesign/core/ToggleButton'
import { Snowflake } from '@phosphor-icons/react'
import { useAppStore } from '@/stores/app-store'

/**
 * Stops the falling snow, or starts it again, in one click where it falls. The settled snow and
 * the presents stay: removing the whole Christmas mode is a choice of Settings, Appearance.
 */
export function SnowfallToggle() {
  const { t } = useTranslation()
  const snowing = useAppStore((s) => s.christmasMode === 'snowing')
  const setChristmasMode = useAppStore((s) => s.setChristmasMode)
  return (
    <ToggleButton
      label={t('christmas.snowfall')}
      tooltip={t(snowing ? 'christmas.stopSnow' : 'christmas.startSnow')}
      icon={<Icon icon={Snowflake} />}
      isIconOnly
      isPressed={snowing}
      onPressedChange={(pressed) => setChristmasMode(pressed ? 'snowing' : 'still')}
      className="picsou-touch-hit shrink-0"
    />
  )
}
