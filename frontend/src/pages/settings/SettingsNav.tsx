import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Text } from '@astryxdesign/core/Text'
import { CaretRight } from '@phosphor-icons/react'
import { useWidthTier } from '@/hooks/use-width-tier'
import { settingsPath } from './settings-paths'
import type { SettingsSection } from './settings-sections'

/**
 * Settings' sections, the member's own then, for an administrator, the instance's: the whole
 * Settings page, each row leading to its section's own page.
 */
export function SettingsNav({ sections }: { sections: SettingsSection[] }) {
  const { t } = useTranslation()
  const [measure, tier] = useWidthTier<HTMLElement>()
  const groups = [
    { key: 'member', title: t('settings.memberGroup'), items: sections.filter((s) => !s.admin) },
    { key: 'admin', title: t('admin.title'), items: sections.filter((s) => s.admin) },
  ].filter((group) => group.items.length > 0)
  // A member's list alone needs no heading; beside Administration's, each group names itself.
  const titled = groups.length > 1

  return (
    // Side by side on a wide page: one list across it would leave each row's arrow a screen away
    // from its name.
    <nav
      ref={measure}
      aria-label={t('settings.title')}
      className={tier === 'wide' ? 'grid grid-cols-2 items-start gap-6' : 'flex flex-col gap-6'}
    >
      {groups.map((group) => (
        <div key={group.key} className="flex flex-col gap-2">
          {titled && (
            <Text type="label" color="secondary">
              {group.title}
            </Text>
          )}
          <Card padding={0}>
            {/* Rows reach the card's edges, the first and last taking its corners: in the card's
                padding, a hovered row touched the sides but stopped short of the top. */}
            <List edge="bleed" density="spacious" hasDividers>
              {group.items.map((section) => (
                <ListItem
                  key={section.id}
                  startContent={<Icon icon={section.icon} />}
                  label={<span>{t(section.labelKey)}</span>}
                  endContent={<Icon icon={CaretRight} color="secondary" />}
                  href={settingsPath(section.id)}
                />
              ))}
            </List>
          </Card>
        </div>
      ))}
    </nav>
  )
}
