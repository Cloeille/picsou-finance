import { useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Icon } from '@astryxdesign/core/Icon'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { UsersThree } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { PageHeader } from '@/components/shared/PageHeader'
import { useAccounts } from '@/features/accounts/hooks'
import type { SharingSettings } from '@/features/family/api'
import { useSharingSettings, useUpdateSharingSettings } from '@/features/family/hooks'
import { useGoals } from '@/features/goals/hooks'
import { formatApiError } from '@/lib/errors'
import { useAuthStore } from '@/stores/auth-store'
import { selectIsAdvancedMode, useAppStore } from '@/stores/app-store'
import { visibleSections } from './settings-sections'

type Level = SharingSettings['sharingLevel']
type Resource = 'ACCOUNT' | 'GOAL'

const LEVELS: Level[] = ['NONE', 'ALL', 'MANUAL']

/**
 * What a member shares with the rest of the household: their accounts and their goals, each
 * private, all shared, or chosen one by one. Managing the members themselves happens in Members
 * and access, which an administrator reaches from here.
 */
export function FamilySettingsPage() {
  const { t } = useTranslation()
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const desktopUnlocked = useAppStore((s) => s.desktopMode && !s.desktopLockEnabled)
  const navigate = useNavigate()
  // Offered only where the section opens: the desktop app keeps it behind advanced mode.
  const canManageMembers = visibleSections({ isAdmin, isAdvancedMode, desktopUnlocked }).some((s) => s.id === 'members')

  return (
    <div className="flex flex-col space-y-6">
      <PageHeader title={t('family.settings.title')} back={{ to: '/settings?tab=system' }} />

      {canManageMembers && (
        <Card padding={5}>
          <CardHeader
            title={t('family.settings.membersTitle')}
            help={t('family.settings.membersHint')}
            actions={
              <Button
                label={t('family.settings.membersOpen')}
                icon={<Icon icon={UsersThree} />}
                variant="secondary"
                size="sm"
                onClick={() => navigate('/settings?tab=members')}
                className="picsou-touch-hit"
              />
            }
          />
        </Card>
      )}

      <div className="grid grid-cols-1 gap-6 lg:grid-cols-2 lg:items-start">
        <SharingCard resource="ACCOUNT" />
        <SharingCard resource="GOAL" />
      </div>
    </div>
  )
}

function SharingCard({ resource }: { resource: Resource }) {
  const { t } = useTranslation()
  const { data: settings, isLoading } = useSharingSettings(resource)
  const update = useUpdateSharingSettings()
  const queryClient = useQueryClient()
  const queryKey = ['family', 'sharing', resource]
  const { data: accounts } = useAccounts()
  const { data: goals } = useGoals()
  const kind = resource === 'ACCOUNT' ? 'accounts' : 'goals'
  // `hidden` matters for accounts only: sharing them all leaves the hidden ones out.
  const items: { id: number; name: string; hidden: boolean }[] =
    resource === 'ACCOUNT'
      ? (accounts ?? []).map((a) => ({ id: a.id, name: a.name, hidden: a.hidden }))
      : (goals ?? []).map((g) => ({ id: g.id, name: g.name, hidden: false }))

  const level: Level = settings?.sharingLevel ?? 'NONE'
  // The server answers "all" with a lone -1; only real ids belong to a chosen list.
  const sharedIds = (settings?.sharedResourceIds ?? []).filter((id) => id !== -1)

  function save(next: { sharingLevel: Level; sharedResourceIds?: number[] }) {
    // Shown before the server answers, and a refetch still under way would bring back the old
    // value over it: it is dropped, the save's own refetch follows.
    void queryClient.cancelQueries({ queryKey })
    queryClient.setQueryData<SharingSettings>(queryKey, (old) =>
      old && { ...old, sharingLevel: next.sharingLevel, sharedResourceIds: next.sharedResourceIds ?? (next.sharingLevel === 'ALL' ? [-1] : []) },
    )
    update.mutate(
      { resourceType: resource, ...next },
      {
        onError: (error) => {
          void queryClient.invalidateQueries({ queryKey })
          toast.error(t('family.settings.saveFailed'), { description: formatApiError(error, t) })
        },
      },
    )
  }

  function changeLevel(next: Level) {
    if (next === level) return
    const previous = { sharingLevel: level, sharedResourceIds: level === 'MANUAL' ? sharedIds : undefined }
    // Choosing one by one starts from what was shared until now, so moving from "all" to a list
    // takes nothing away until the member unticks it.
    const start = level === 'ALL' ? items.filter((i) => !i.hidden).map((i) => i.id) : sharedIds
    save({ sharingLevel: next, sharedResourceIds: next === 'MANUAL' ? start : undefined })
    // Saved at once: a slip that shares everything is put back with one click.
    toast(t('family.settings.saved'), { action: { label: t('common.undo'), onClick: () => save(previous) } })
  }

  function toggle(id: number) {
    // Read from the cache, not from this render: two quick ticks both land before React renders
    // the first, and the second must build on it.
    const current = (queryClient.getQueryData<SharingSettings>(queryKey)?.sharedResourceIds ?? []).filter((i) => i !== -1)
    const next = current.includes(id) ? current.filter((i) => i !== id) : [...current, id]
    save({ sharingLevel: 'MANUAL', sharedResourceIds: next })
  }

  return (
    <Card padding={5}>
      <CardHeader title={t(`family.settings.${kind}Title`)} />
      {isLoading ? (
        <Skeleton height={72} />
      ) : (
        <div className="flex flex-col gap-4">
          <div className="flex flex-col gap-2">
            <SegmentedControl
              label={t(`family.settings.${kind}ShareLabel`)}
              value={level}
              onChange={(value) => changeLevel(value as Level)}
            >
              {LEVELS.map((l) => (
                <SegmentedControlItem
                  key={l}
                  value={l}
                  label={t(l === 'NONE' ? 'family.settings.shareNone' : l === 'ALL' ? 'family.settings.shareAll' : 'family.settings.shareManual')}
                />
              ))}
            </SegmentedControl>
            <Text type="supporting" color="secondary">
              {t(`family.settings.${kind}${level === 'NONE' ? 'None' : level === 'ALL' ? 'All' : 'Manual'}`)}
            </Text>
          </div>

          {level === 'MANUAL' &&
            (items.length === 0 ? (
              <Text type="supporting" color="secondary">{t(`family.settings.${kind}Empty`)}</Text>
            ) : (
              <ul className="flex flex-col gap-3" aria-label={t(`family.settings.${kind}Title`)}>
                {items.map((item) => (
                  <li key={item.id} className="min-w-0">
                    <CheckboxInput label={item.name} value={sharedIds.includes(item.id)} onChange={() => toggle(item.id)} />
                  </li>
                ))}
              </ul>
            ))}
        </div>
      )}
    </Card>
  )
}
