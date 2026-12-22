import { useTranslation } from 'react-i18next'
import { Info } from '@phosphor-icons/react'
import { Badge } from '@astryxdesign/core/Badge'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Text } from '@astryxdesign/core/Text'
import { CardHeader } from '@/components/shared/CardHeader'
import { FactRow, FactTable } from '@/components/shared/FactTable'
import { formatDecimal, formatPercent } from '@/lib/utils'
import { useMoney } from '@/hooks/use-money'
import type { WealthAlert, WealthPyramid, WealthTierLine } from '@/types/api'

/** Gap in points beyond which a tier's distance to its target is worth saying in euros. */
const NOTABLE_GAP = 5

/**
 * The tab's conclusion, in one sentence, from the most pressing fact down: no score at all, a
 * cushion short of its target, money to move between tiers, or nothing to do. Observations,
 * not advice: the targets are the member's own.
 */
function Conclusion({ pyramid }: { pyramid: WealthPyramid }) {
  const { t } = useTranslation()
  const { safetyNet, score } = pyramid
  // The wire format drops null fields: `== null` covers an absent one too.
  const sentence =
    score.global == null
      ? t('analysis.balance.conclusion.notRated')
      : safetyNet.known && safetyNet.coverage != null && safetyNet.coverage < 1
        ? t('analysis.balance.conclusion.cushionShort', {
            percent: formatPercent(safetyNet.coverage * 100, { fractionDigits: 0 }),
          })
        : score.allocation != null && score.misplacedPercent >= NOTABLE_GAP
          ? t('analysis.balance.conclusion.misplaced', { percent: formatPercent(score.misplacedPercent) })
          : t('analysis.balance.conclusion.onTarget')
  return <Text type="large" weight="semibold">{sentence}</Text>
}

/** The score, what it measures and what moves it, folded under the conclusion. */
function ScoreDetails({ pyramid }: { pyramid: WealthPyramid }) {
  const { t } = useTranslation()
  const { safetyNet, score } = pyramid
  const outOf100 = (value: number | null | undefined) =>
    value == null ? t('analysis.score.notRated') : t('analysis.balance.outOf100', { value })

  // The note and what makes it up, one a line. How it is computed is behind the note's icon:
  // it used to open from a line of its own, under the note, and say it in a paragraph.
  return (
    <FactTable>
      {score.global != null && (
        <FactRow
          id="score"
          label={t('analysis.balance.scoreLabel')}
          help={{ label: t('analysis.balance.howTitle'), content: t('analysis.balance.howBody') }}
          value={t('analysis.balance.outOf100', { value: score.global })}
        />
      )}
      <FactRow id="safetyNet" label={t('analysis.balance.safetyNetPart')} value={outOf100(safetyNet.known ? safetyNet.score : null)} />
      <FactRow id="allocation" label={t('analysis.balance.allocationPart')} value={outOf100(score.allocation)} />
      {score.cryptoPenalty > 0 && (
        <FactRow
          id="cryptoPenalty"
          label={t('analysis.score.cryptoPenalty')}
          value={t('analysis.balance.minusPoints', { value: formatDecimal(score.cryptoPenalty, 1) })}
        />
      )}
      {score.leverageBonus > 0 && (
        <FactRow
          id="leverageBonus"
          label={t('analysis.score.leverageBonus')}
          value={t('analysis.balance.plusPoints', { value: formatDecimal(score.leverageBonus, 1) })}
        />
      )}
    </FactTable>
  )
}

function Alerts({ alerts }: { alerts: WealthAlert[] }) {
  const { t } = useTranslation()
  const money = useMoney()
  if (alerts.length === 0) return null

  return (
    <div className="flex flex-col gap-2 border-t border-border pt-4">
      <Text weight="medium">{t('analysis.alertsTitle')}</Text>
      <ul className="flex flex-col gap-2">
        {alerts.map((alert) => (
          <li key={`${alert.code}-${alert.label ?? ''}`} className="flex items-start gap-2.5">
            <span className="mt-0.5 flex shrink-0 text-muted-foreground" aria-hidden>
              <Icon icon={Info} />
            </span>
            <Text color="secondary">
              {t(`analysis.alerts.${alert.code}`, {
                label: alert.label ? t(`analysis.tiers.${alert.label}`, alert.label) : '',
                percent: formatPercent(alert.percent, { fractionDigits: 0 }),
                value: money.amount(alert.valueEur),
              })}
            </Text>
          </li>
        ))}
      </ul>
    </div>
  )
}

/**
 * One investment tier: its share against the target marked on the same bar, its value, and,
 * once the gap is worth acting on, that gap in euros, which a member can act on where "−6.4
 * points" is not. Every bar is the app's one green: the name on each row says which tier it is.
 */
function TierRow({ line }: { line: WealthTierLine }) {
  const { t } = useTranslation()
  const money = useMoney()
  const name = t(`analysis.tiers.${line.tier}`)
  const whole = (v: number) => money.amount(v, undefined, { maximumFractionDigits: 0 })
  const gapEur = line.valueEur - line.targetEur
  const notable = Math.abs(line.gapPercent) >= NOTABLE_GAP
  const targetPercent = formatPercent(line.targetPercent, { fractionDigits: 0 })

  return (
    <li className="flex flex-col gap-2 border-b border-border py-3.5 first:pt-0 last:border-b-0 last:pb-0">
      <div className="flex items-baseline justify-between gap-3">
        <Text weight="medium" className="min-w-0">{name}</Text>
        <Text weight="semibold" hasTabularNumbers>{formatPercent(line.actualPercent)}</Text>
      </div>
      <ProgressBar
        label={t('analysis.balance.tierBar', { tier: name, percent: formatPercent(line.actualPercent) })}
        isLabelHidden
        value={Math.min(100, Math.max(0, line.actualPercent))}
        marks={line.targetPercent > 0 ? [{ value: Math.min(100, line.targetPercent), label: t('analysis.balance.targetMark', { percent: targetPercent }) }] : undefined}
      />
      {/* One line under the bar: how far from its target when that matters, else the target.
          The amount and the target's amount at either end of a second line read as a pair of
          unrelated figures. */}
      <Text type="supporting" color="secondary" hasTabularNumbers>
        {notable
          ? t(gapEur > 0 ? 'analysis.balance.aboveTarget' : 'analysis.balance.belowTarget', {
              amount: whole(Math.abs(gapEur)),
              percent: targetPercent,
            })
          : t('analysis.balance.targetMark', { percent: targetPercent })}
      </Text>
    </li>
  )
}

function SafetyNetCard({
  pyramid,
  onConfigureExpenses,
}: {
  pyramid: WealthPyramid
  onConfigureExpenses?: () => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const { safetyNet } = pyramid
  const whole = (v: number) => money.amount(v, undefined, { maximumFractionDigits: 0 })
  const coverage = safetyNet.coverage
  const short = safetyNet.known && coverage != null && coverage < 1

  return (
    <Card padding={5}>
      <CardHeader
        title={t('analysis.safetyNet.cardTitle')}
        actions={
          !safetyNet.known ? (
            <Button
              variant="secondary"
              size="sm"
              label={t('analysis.safetyNet.configureCta')}
              isDisabled={!onConfigureExpenses}
              onClick={onConfigureExpenses}
            />
          ) : undefined
        }
      />
      <div className="flex flex-col gap-3">
        {/* The figure alone on its line: its target is a line of the table below. */}
        <Text type="display-3" weight="semibold" hasTabularNumbers>{whole(safetyNet.valueEur)}</Text>
        {safetyNet.known && coverage != null && (
          <>
            <ProgressBar
              label={t('analysis.safetyNet.cardTitle')}
              isLabelHidden
              value={Math.min(100, coverage * 100)}
              // Short of its target, the cushion is a risk to watch, not a failure.
              variant={short ? 'warning' : 'accent'}
            />
            <div className="flex flex-wrap items-center gap-2">
              {short && (
                <Badge
                  variant="warning"
                  label={t('analysis.safetyNet.short', { value: formatPercent(coverage * 100, { fractionDigits: 0 }) })}
                />
              )}
              {!short && safetyNet.excessEur === 0 && <Badge variant="success" label={t('analysis.safetyNet.covered')} />}
            </div>
          </>
        )}
        {!safetyNet.known && <Text color="secondary">{t('analysis.safetyNet.unknown')}</Text>}
        {(safetyNet.known || safetyNet.dailyCashEur > 0) && (
          <FactTable className="mt-1">
            {safetyNet.known && (
              <FactRow id="target" label={t('analysis.balance.targetLabel')} value={whole(safetyNet.targetEur ?? 0)} />
            )}
            {safetyNet.excessEur > 0 && (
              <FactRow
                id="excess"
                label={t('analysis.safetyNet.excess')}
                help={{ label: t('analysis.safetyNet.excess'), content: t('analysis.balance.excessHint', { amount: whole(safetyNet.excessEur) }) }}
                value={whole(safetyNet.excessEur)}
              />
            )}
            {safetyNet.dailyCashEur > 0 && (
              <FactRow
                id="dailyCash"
                label={t('analysis.balance.dailyCashLabel')}
                help={{ label: t('analysis.balance.dailyCashLabel'), content: t('analysis.balance.dailyCash', { amount: whole(safetyNet.dailyCashEur) }) }}
                value={whole(safetyNet.dailyCashEur)}
              />
            )}
          </FactTable>
        )}
      </div>
    </Card>
  )
}

/**
 * Analysis → Équilibre: one sentence on where the patrimoine stands against the member's own
 * targets, the score explained beneath it, then the cushion and the investment tiers.
 */
export function PyramidSection({
  pyramid,
  onConfigureExpenses,
}: {
  pyramid: WealthPyramid
  onConfigureExpenses?: () => void
}) {
  const { t } = useTranslation()

  return (
    <div className="flex flex-col gap-4">
      <Card padding={5}>
        <div className="flex flex-col gap-4">
          <Conclusion pyramid={pyramid} />
          <ScoreDetails pyramid={pyramid} />
          <Alerts alerts={pyramid.alerts} />
        </div>
      </Card>

      <div className="grid items-start gap-4 lg:grid-cols-2">
        <SafetyNetCard pyramid={pyramid} onConfigureExpenses={onConfigureExpenses} />
        <Card padding={5}>
          <CardHeader title={t('analysis.allocationCardTitle')} help={t('analysis.balance.allocationHint')} />
          <ul className="flex flex-col">
            {pyramid.tiers.map((line) => (
              <TierRow key={line.tier} line={line} />
            ))}
          </ul>
        </Card>
      </div>
    </div>
  )
}
