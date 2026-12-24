import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Triangle, SlidersHorizontal } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { EmptyState } from '@astryxdesign/core/EmptyState'
import { Icon } from '@astryxdesign/core/Icon'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Tab, TabList } from '@astryxdesign/core/TabList'
import { PageHeader } from '@/components/shared/PageHeader'
import { ErrorState } from '@/components/shared/ErrorState'
import { RefreshFailed } from '@/components/shared/RefreshFailed'
import { SlowLoadingNotice } from '@/components/shared/SlowLoadingNotice'
import { useAllocationTargets, useDiversification, useWealthPyramid } from '@/features/analysis/hooks'
import { PyramidSection } from './PyramidSection'
import { DiversificationSection } from './DiversificationSection'
import { ProjectionSection } from './ProjectionSection'
import { SimulationSection } from './SimulationSection'
import {
  AllocationTargetsModal,
  type AllocationTargetsFocusField,
} from './AllocationTargetsModal'

type AnalysisTab = 'pyramid' | 'diversification' | 'projection' | 'simulation'

const PANEL_ID = 'analysis-panel'

export function AnalysisPage() {
  const { t } = useTranslation()
  const pyramid = useWealthPyramid()
  const targets = useAllocationTargets()
  const diversification = useDiversification()
  const [editing, setEditing] = useState(false)
  const [targetsInitialFocus, setTargetsInitialFocus] = useState<
    AllocationTargetsFocusField | undefined
  >(undefined)
  const [activeTab, setActiveTab] = useState<AnalysisTab>('pyramid')

  function openTargets(initialFocus?: AllocationTargetsFocusField) {
    setTargetsInitialFocus(initialFocus)
    setEditing(true)
  }

  function handleTargetsOpenChange(open: boolean) {
    setEditing(open)
    if (!open) setTargetsInitialFocus(undefined)
  }

  // Net of the mortgage, the total can be zero while a shock still moves the assets behind it.
  const hasWealth = pyramid.data != null && (
    pyramid.data.totalAssetsEur !== 0 ||
    pyramid.data.safetyNet.valueEur + pyramid.data.safetyNet.dailyCashEur !== 0 ||
    pyramid.data.tiers.some((tier) =>
      tier.accounts.some((line) => line.valueEur !== 0 || (line.grossValueEur ?? 0) !== 0),
    )
  )

  const tabs: AnalysisTab[] = ['pyramid', 'diversification', 'projection', 'simulation']

  return (
    <div className="flex min-h-0 flex-1 flex-col space-y-6">
      <PageHeader
        title={t('analysis.title')}
        actions={
          <Button
            variant="secondary"
            icon={<Icon icon={SlidersHorizontal} />}
            label={t('analysis.editTargets')}
            isDisabled={!targets.data}
            onClick={() => openTargets()}
          />
        }
      />

      {pyramid.isLoading && (
        <div>
          <SlowLoadingNotice />
          <div className="flex flex-col gap-4" aria-busy="true">
            <Skeleton height={120} index={0} />
            <div className="grid gap-4 lg:grid-cols-2">
              <Skeleton height={240} index={1} />
              <Skeleton height={240} index={2} />
            </div>
          </div>
        </div>
      )}

      {pyramid.isError && pyramid.data && <RefreshFailed onRetry={() => pyramid.refetch()} />}
      {pyramid.isError && !pyramid.data && (
        <ErrorState
          title={t('analysis.error')}
          onRetry={() => void pyramid.refetch()}
        />
      )}

      {pyramid.data && !hasWealth && (
        <Card padding={5}>
          <EmptyState
            icon={<Icon icon={Triangle} />}
            title={t('analysis.empty.title')}
            description={t('analysis.empty.description')}
          />
        </Card>
      )}

      {pyramid.data && hasWealth && (
        <div className="flex flex-col gap-6">
          {/* As on Accounts: the strip scrolls sideways on a phone, its first label on the
              title's line, the page's plain div giving the gutter Astryx reads. */}
          <TabList
            value={activeTab}
            onChange={(v) => setActiveTab(v as AnalysisTab)}
            role="tablist"
            aria-label={t('analysis.title')}
            edge="outsetStart"
            hasDivider
            className="[--container-padding-inline-start:1rem]"
          >
            {tabs.map((id) => (
              <Tab key={id} value={id} label={t(`analysis.tabs.${id}`)} panelId={PANEL_ID} />
            ))}
          </TabList>

          <div id={PANEL_ID} role="tabpanel" aria-label={t(`analysis.tabs.${activeTab}`)}>
            {activeTab === 'pyramid' && (
              <PyramidSection
                pyramid={pyramid.data}
                onConfigureExpenses={targets.data ? () => openTargets('expenses') : undefined}
              />
            )}

            {activeTab === 'diversification' && (
              diversification.isError && !diversification.data ? (
                <ErrorState title={t('analysis.error')} onRetry={() => void diversification.refetch()} />
              ) : diversification.isLoading ? (
                <div>
                  <SlowLoadingNotice />
                  <div aria-busy="true"><Skeleton height={288} /></div>
                </div>
              ) : diversification.data ? (
                <div className="flex flex-col gap-4">
                  {diversification.isError && <RefreshFailed onRetry={() => diversification.refetch()} />}
                  <DiversificationSection data={diversification.data} />
                </div>
              ) : null
            )}

            {activeTab === 'projection' && <ProjectionSection />}

            {activeTab === 'simulation' && <SimulationSection
                pyramid={pyramid.data}
                onConfigureExpenses={targets.data ? () => openTargets('expenses') : undefined}
              />}
          </div>
        </div>
      )}

      <AllocationTargetsModal
        open={editing}
        onOpenChange={handleTargetsOpenChange}
        targets={targets.data}
        initialFocus={targetsInitialFocus}
      />
    </div>
  )
}
