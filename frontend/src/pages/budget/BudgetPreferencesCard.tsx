import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useNavigate } from 'react-router'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Selector } from '@astryxdesign/core/Selector'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Slider } from '@astryxdesign/core/Slider'
import { Switch } from '@astryxdesign/core/Switch'
import { GearSix } from '@phosphor-icons/react'
import { ErrorState } from '@/components/shared/ErrorState'
import { useBudgetSettings, useUpdateBudgetSettings } from '@/features/budget/hooks'
import { buildBackState } from '@/lib/back-navigation'
import { formatApiError } from '@/lib/errors'
import { formatDate, formatPercent, getLocale } from '@/lib/utils'
import { useAuthStore } from '@/stores/auth-store'
import { selectIsAdvancedMode, useAppStore } from '@/stores/app-store'
import type { AiCategorizationMode, BudgetSettingsRequest } from '@/types/api'
import { CardHeader } from '@/components/shared/CardHeader'
import { settingsPath } from '@/pages/settings/settings-sections'

const AI_MODES: AiCategorizationMode[] = ['SUGGEST', 'AUTO_HIGH_CONFIDENCE', 'AUTO_ALL']
// Up to the 28th, so the day exists in every month.
const CYCLE_DAYS = Array.from({ length: 28 }, (_, i) => String(i + 1))

/**
 * The member's budget preferences: the day the budget month starts, the online logos, and how
 * the AI files what the rules left. Each saves as it changes; the controls wait while a save is
 * under way, since each save sends every preference and two at once could undo each other.
 */
export function BudgetPreferencesCard() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const location = useLocation()
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const setAdvancedMode = useAppStore((s) => s.setAdvancedMode)
  const { data, isLoading, isError, refetch } = useBudgetSettings()
  const update = useUpdateBudgetSettings()
  const logoHintId = useId()
  // The threshold while the thumb moves; null shows the saved one. Only the release saves.
  const [threshold, setThreshold] = useState<number | null>(null)

  function save(patch: Partial<BudgetSettingsRequest>) {
    if (!data) return
    update.mutate(
      {
        cycleStartDay: data.cycleStartDay,
        logoFetchEnabled: data.logoFetchEnabled,
        aiMode: data.aiMode,
        aiConfidenceThreshold: data.aiConfidenceThreshold,
        ...patch,
      },
      {
        // The control springs back to the stored value: without a word it would look ignored.
        onError: (err) => toast.error(formatApiError(err, t, 'budget.settings.saveFailed')),
        // The hook waits for the refreshed settings, so the slider hands over without a jump.
        onSettled: () => setThreshold(null),
      },
    )
  }

  const aiHint = data?.aiAvailable
    ? t('budget.settings.aiAvailableHint')
    : isAdmin
      ? t('budget.settings.aiMissingAdmin')
      : t('budget.settings.aiMissingMember')

  return (
    <Card padding={5}>
      <CardHeader title={t('budget.settings.preferencesTitle')} />
      {isLoading && <Skeleton height={180} />}
      {!isLoading && isError && !data && (
        <ErrorState message={t('budget.settings.error')} onRetry={() => void refetch()} />
      )}
      {data && (
        <>
          <List edge="outset" hasDividers>
            <ListItem
              // Nodes, not strings: Astryx cuts a string label or description on one line.
              label={<span>{t('budget.settings.cycleTitle')}</span>}
              description={
                <span>
                  {t('budget.settings.cycleDescription', {
                    start: formatDate(data.currentCycleStart, getLocale()),
                    end: formatDate(data.currentCycleEnd, getLocale()),
                  })}
                </span>
              }
              endContent={
                <Selector
                  label={t('budget.settings.cycleTitle')}
                  isLabelHidden
                  width={88}
                  presentation="adaptive"
                  options={CYCLE_DAYS}
                  value={String(data.cycleStartDay)}
                  isDisabled={update.isPending}
                  onChange={(value) => save({ cycleStartDay: Number(value) })}
                />
              }
            />
            <ListItem
              label={<span>{t('budget.settings.logoTitle')}</span>}
              description={<span id={logoHintId}>{t('budget.settings.logoHint')}</span>}
              endContent={
                <Switch
                  label={t('budget.settings.logoTitle')}
                  isLabelHidden
                  aria-describedby={logoHintId}
                  value={data.logoFetchEnabled}
                  isDisabled={update.isPending}
                  onChange={(checked) => save({ logoFetchEnabled: checked })}
                />
              }
            />
            {/* No on/off switch: the provider an administrator configures is what makes AI
                filing available, and it runs only from "Automate", on the rows to file. */}
            <ListItem label={<span>{t('budget.settings.aiTitle')}</span>} description={<span>{aiHint}</span>} />
          </List>

          {data.aiAvailable && (
            // Under the AI's line, as wide as a form: the slider is hard to aim across a whole card.
            <div className="flex max-w-md flex-col gap-5 pt-2 pb-1">
              <Selector
                label={t('budget.settings.aiModeLabel')}
                width="100%"
                presentation="adaptive"
                options={AI_MODES.map((mode) => ({
                  value: mode,
                  label: t(`budget.settings.aiModeOption.${mode}`),
                  description: t(`budget.settings.aiModeHint.${mode}`),
                }))}
                value={data.aiMode}
                isDisabled={update.isPending}
                onChange={(value) => save({ aiMode: value as AiCategorizationMode })}
              />
              {data.aiMode === 'AUTO_HIGH_CONFIDENCE' && (
                <Slider
                  label={t('budget.settings.aiThresholdLabel')}
                  description={t('budget.settings.aiThresholdHint')}
                  min={0}
                  max={100}
                  step={5}
                  valueDisplay="text"
                  formatValue={(value) => formatPercent(value, { fractionDigits: 0 })}
                  value={threshold ?? data.aiConfidenceThreshold}
                  isDisabled={update.isPending}
                  onChange={setThreshold}
                  onChangeEnd={(value: number) => {
                    if (value !== data.aiConfidenceThreshold) save({ aiConfidenceThreshold: value })
                    else setThreshold(null)
                  }}
                />
              )}
            </div>
          )}

          {isAdmin && (
            <div className="pt-3">
              <Button
                label={data.aiAvailable ? t('budget.categorize.aiSettings') : t('budget.categorize.configureAi')}
                icon={<Icon icon={GearSix} />}
                variant="secondary"
                size="sm"
                onClick={() => {
                  // The AI section of Settings is an advanced-mode surface.
                  if (!isAdvancedMode) setAdvancedMode(true)
                  navigate(settingsPath('ai'), { state: buildBackState(location) })
                }}
              />
            </div>
          )}
        </>
      )}
    </Card>
  )
}
