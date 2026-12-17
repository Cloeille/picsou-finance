import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Text } from '@astryxdesign/core/Text'
import { CaretRight } from '@phosphor-icons/react'
import { settingsPath, type SettingsSectionId } from './settings-paths'
import type { SettingsSection } from './settings-sections'

interface SettingsNavProps {
  sections: SettingsSection[]
  /** The section shown beside the list; none while the list is the whole page. */
  current: SettingsSectionId | null
  /**
   * `menu`: the list is the page, on a phone or a tablet, each row leading to its section.
   * `side`: the list stands beside the section shown, which it marks.
   */
  variant: 'menu' | 'side'
}

/** Settings' sections, the member's own then, for an administrator, the instance's. */
export function SettingsNav({ sections, current, variant }: SettingsNavProps) {
  const { t } = useTranslation()
  const groups = [
    { key: 'member', title: null, items: sections.filter((s) => !s.admin) },
    { key: 'admin', title: t('admin.title'), items: sections.filter((s) => s.admin) },
  ].filter((group) => group.items.length > 0)

  return (
    <nav aria-label={t('settings.title')} className="flex flex-col gap-6">
      {groups.map((group) => {
        const list = (
          <List edge="outset" hasDividers={variant === 'menu'} density={variant === 'side' ? 'compact' : undefined}>
            {group.items.map((section) => (
              <ListItem
                key={section.id}
                startContent={<Icon icon={section.icon} />}
                label={<span>{t(section.labelKey)}</span>}
                endContent={variant === 'menu' ? <Icon icon={CaretRight} color="secondary" /> : undefined}
                href={settingsPath(section.id)}
                isSelected={variant === 'side' && section.id === current}
                // The row is a link to a page: it is the current page, not merely a selected item.
                aria-current={variant === 'side' && section.id === current ? 'page' : undefined}
              />
            ))}
          </List>
        )
        return (
          <div key={group.key} className="flex flex-col gap-2">
            {group.title && (
              <Text type="label" color="secondary" className={variant === 'side' ? undefined : 'px-1'}>
                {group.title}
              </Text>
            )}
            {variant === 'menu' ? <Card padding={2}>{list}</Card> : list}
          </div>
        )
      })}
    </nav>
  )
}
