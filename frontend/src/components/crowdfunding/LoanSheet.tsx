import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { PencilSimple, Trash } from '@phosphor-icons/react'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { DetailPanel } from '@/components/shared/DetailPanel'
import { HoldingLogo } from '@/components/shared/HoldingLogo'
import { ValueChart } from '@/components/shared/ValueChart'
import { useCrowdfundingLoan, useManualLoanMutations } from '@/features/accounts/hooks'
import { useIsMobile } from '@/hooks/use-mobile'
import { useMoney } from '@/hooks/use-money'
import { formatApiError } from '@/lib/errors'
import { signedAmountClass } from '@/lib/money'
import { cn, formatDate, formatPercent, localeFromLanguage, toDate, toLocalIsoDate } from '@/lib/utils'
import type { CrowdfundingInstalment } from '@/types/api'
import { capitalCurve, curveForRange, type LoanRange } from './loan-capital'
import { ManualLoanDialog } from './ManualLoanDialog'
import { RepaymentsChart } from './RepaymentsChart'
import { lastPaidMonth, loanRepaymentMonths, repaymentSeries } from './repayment-series'
import { LOAN_STATE_KEY, isCapitalizedInterest, knownAmount, loanLogoUrl, loanRate, loanState, platformName } from './loan-display'

/** The account's periods but the day; a loan's sheet opens on its whole life (most last under two years). */
const RANGES: readonly LoanRange[] = ['7D', '1M', '3M', 'YTD', '1Y', 'ALL']

const PRODUCT_LABEL_KEY: Record<string, string> = {
  OPERATION: 'crowdfunding.product.OPERATION',
  RENTAL: 'crowdfunding.product.RENTAL',
}

interface LoanSheetProps {
  accountId: number
  /** The loan shown; kept while the sheet closes, so its content does not change as it slides out. */
  loanId: number | null
  open: boolean
  onClose: () => void
  /** The account's platform, named on a loan entered by hand. */
  platform?: string | null
  /** The member may write the account's loans: its owner, and no connector imports into it. */
  canRecord?: boolean
}

/**
 * One loan, in the same panel as a position's: what it still owes and what it made, the capital
 * it has owed over a period, its facts (rate, state, dates, what went in and came back), and the
 * whole schedule.
 */
export function LoanSheet({ accountId, loanId, open, onClose, platform, canRecord = false }: LoanSheetProps) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const isPhone = useIsMobile()
  // Read on each render: a phone can keep the page open past midnight.
  const today = toLocalIsoDate()
  // The server undoes only a payment made before its due date, by its own clock: a day ahead of
  // the browser's at most, so the undo is offered only past tomorrow, whatever the time zone.
  const next = toDate(today)
  next.setDate(next.getDate() + 1)
  const tomorrow = toLocalIsoDate(next)
  // Where paid ends and scheduled begins: the same day as `today`, read on each render.
  const todayMs = toDate(today).getTime()
  const { data: loan, isError } = useCrowdfundingLoan(accountId, loanId)
  // A previous loan's data must not show under the next one's id while it loads.
  const current = loan && loan.id === loanId && Array.isArray(loan.instalments) ? loan : undefined
  // The capital the loan has owed so far, ending today: the schedule below lists what is to come.
  const history = current
    ? capitalCurve(current, current.instalments, todayMs).map(point => ({
      date: toLocalIsoDate(new Date(point.time)),
      total: point.owed,
    }))
    : []
  const [range, setRange] = useState<LoanRange>('ALL')
  // Unchosen, a loan that has paid something opens on its repayments, one that has not on what it owes.
  const [chosenView, setChartView] = useState<'repayments' | 'owed' | null>(null)
  // The sheet stays mounted from one loan to the next: each opens on its whole life and its own view.
  const [chartLoanId, setChartLoanId] = useState(loanId)
  if (loanId !== chartLoanId) {
    setChartLoanId(loanId)
    setRange('ALL')
    setChartView(null)
  }
  // What the loan paid back each month, from its paid instalments, over its whole life.
  const repaidMonths = current ? loanRepaymentMonths(current.instalments, today) : []
  const chartView = chosenView ?? (lastPaidMonth(repaidMonths) ? 'repayments' : 'owed')
  const points = curveForRange(history, range, toDate(today)).map(point => ({ t: toDate(point.date).getTime(), total: point.total }))
  // A repaid loan made its realized amount (a loss after a default), as the finished loans say;
  // a running one, so far, its interest. A repaid loan without a realized amount is unknown, not
  // its interest.
  const result = current ? (current.repaid ? current.realizedEur ?? null : current.gainEur) : null
  const resultPercent = current
    ? (current.repaid
      ? (current.realizedEur != null && current.investedEur > 0 ? current.realizedEur / current.investedEur * 100 : null)
      : current.gainPercent ?? null)
    : null
  const rangeLabel = (r: LoanRange) =>
    r === 'YTD' ? String(toDate(today).getFullYear()) : t(isPhone ? `holdings.rangesShort.${r}` : `holdings.ranges.${r}`)
  const productKey = current ? PRODUCT_LABEL_KEY[current.product] : undefined
  // A loan entered by hand: the member edits it, deletes it and marks its instalments paid.
  // Entered by hand, and still the member's to change: the server refuses the rest.
  const manual = current?.provider === 'MANUAL' && canRecord
  const mutations = useManualLoanMutations(accountId)
  const [editing, setEditing] = useState(false)
  const [deleting, setDeleting] = useState(false)
  // An action's error belongs to its loan: another loan opened in the same sheet does not show it.
  const [actionFailure, setActionFailure] = useState<{ loanId: number | null; message: string } | null>(null)
  const actionError = actionFailure && actionFailure.loanId === loanId ? actionFailure.message : null
  const setActionError = (message: string | null) => setActionFailure(message == null ? null : { loanId, message })
  // The server pays what falls due by itself. Early payments go in order: only the first owed can
  // be marked paid, and only the last paid, when not yet due, unmarked.
  const firstOwed = current ? current.instalments.findIndex(line => !line.paid) : -1
  const lastPaid = current ? (firstOwed === -1 ? current.instalments.length : firstOwed) - 1 : -1
  const toggle = async (line: CrowdfundingInstalment) => {
    if (!current || line.number == null) return
    setActionError(null)
    try {
      // No date sent: the server pays it on its due date, or on its own today when ahead of it.
      await mutations.setPaid.mutateAsync({ loanId: current.id, number: line.number, paid: !line.paid })
    } catch (err) {
      setActionError(formatApiError(err, t))
    }
  }

  return (
    <>
    <DetailPanel
      isOpen={open && loanId != null}
      onClose={onClose}
      title={current?.name ?? t('crowdfunding.sheet.title')}
      subtitle={current
        ? [productKey ? t(productKey) : null, platformName(current, platform)].filter(Boolean).join(' · ')
        : undefined}
      width={560}
      phoneHeight="tall"
      footer={manual ? (
        <div className="grid auto-cols-fr grid-flow-col gap-3">
          <Button label={t('common.edit')} variant="secondary" icon={<Icon icon={PencilSimple} />} onClick={() => setEditing(true)} className="picsou-touch-hit" />
          <Button label={t('common.delete')} variant="destructive" icon={<Icon icon={Trash} />} onClick={() => { setActionError(null); setDeleting(true) }} className="picsou-touch-hit" />
        </div>
      ) : undefined}
    >
      {current ? (
        <div className="flex min-w-0 flex-col gap-6">
          {/* What it still owes, and what it made, as a position's value and its gain. */}
          <div className="flex items-start justify-between gap-4">
            <div className="flex items-center gap-3">
              <HoldingLogo
                logoUrl={loanLogoUrl(current)}
                ticker={platformName(current, platform)}
                name={current.name}
                className="size-11 [&_[data-slot=avatar-fallback]]:text-sm"
              />
              <div className="flex min-w-0 flex-col gap-1">
                <Text type="label" color="secondary">{t('crowdfunding.remaining')}</Text>
                <Text type="display-3" weight="semibold" hasTabularNumbers>{money.amount(current.remainingEur)}</Text>
              </div>
            </div>
            <div className="flex flex-col items-end gap-1">
              <Text type="label" color="secondary">{t(current.repaid ? 'crowdfunding.finished.realized' : 'crowdfunding.gain')}</Text>
              <span className={cn('flex flex-col items-end font-medium tabular-nums', result != null && signedAmountClass(result))}>
                {result != null ? <CurrencyDisplay value={result} showSign /> : '\u2014'}
                {resultPercent != null && (
                  <span className="text-sm">{formatPercent(resultPercent, { signed: true })}</span>
                )}
              </span>
            </div>
          </div>

          {current.late && <div><Badge variant="error" label={t('crowdfunding.late')} /></div>}

          {(history.length >= 2 || repaidMonths.length > 0) && (
            <div className="flex flex-col gap-4">
              {/* The account card's toggle: what the loan paid back, or what it still owes. */}
              <SegmentedControl
                label={t('crowdfunding.sheet.charts')}
                value={chartView}
                onChange={(v) => setChartView(v as 'repayments' | 'owed')}
                layout="fill"
              >
                <SegmentedControlItem value="repayments" label={t('crowdfunding.history.repayments')} />
                <SegmentedControlItem value="owed" label={t('crowdfunding.sheet.capitalCurve')} />
              </SegmentedControl>
              <SegmentedControl
                label={t('dashboard.period')}
                value={range}
                onChange={(v) => setRange(v as LoanRange)}
                size="sm"
                layout="fill"
              >
                {RANGES.map((r) => (
                  <SegmentedControlItem key={r} value={r} label={rangeLabel(r)} className={isPhone ? 'flex-auto' : undefined} />
                ))}
              </SegmentedControl>
              {chartView === 'repayments' ? (
                <RepaymentsChart
                  bars={repaymentSeries(repaidMonths, range, toDate(today))}
                  lastPaidMonth={lastPaidMonth(repaidMonths)}
                />
              ) : points.length < 2 ? (
                <div className="flex h-[220px] items-center justify-center">
                  <Text color="secondary">{t('dashboard.noHistoryForRange')}</Text>
                </div>
              ) : (
                <ValueChart points={points} label={t('crowdfunding.sheet.capitalCurve')} stepped />
              )}
            </div>
          )}

          <MetadataList columns={2} label={{ position: 'top' }}>
            <MetadataListItem label={t('crowdfunding.rate')}>
              <span className="tabular-nums">{loanRate(current)}</span>
            </MetadataListItem>
            <MetadataListItem label={t('crowdfunding.status')}>{t(LOAN_STATE_KEY[loanState(current)])}</MetadataListItem>
            <MetadataListItem label={t('crowdfunding.sheet.collectedOn')}>
              <span className="tabular-nums">{formatDate(current.collectedOn, locale)}</span>
            </MetadataListItem>
            <MetadataListItem label={t('crowdfunding.sheet.maturityOn')}>
              <span className="tabular-nums">{formatDate(current.maturityOn, locale)}</span>
            </MetadataListItem>
            <MetadataListItem label={t('crowdfunding.invested')}>
              <span className="tabular-nums">{money.amount(current.investedEur)}</span>
            </MetadataListItem>
            <MetadataListItem label={t('crowdfunding.capitalRepaid')}>
              <span className="tabular-nums">{money.amount(current.capitalRepaidEur)}</span>
            </MetadataListItem>
            <MetadataListItem label={t('crowdfunding.interest')}>
              <span className="flex flex-col">
                <span className="tabular-nums">{money.amount(current.interestEur)}</span>
                {/* interestEur already counts the bonus and the penalty: shown apart, never added again. */}
                {(current.bonusEur !== 0 || current.penaltyEur !== 0) && (
                  <Text type="supporting" color="secondary" hasTabularNumbers>
                    {current.bonusEur !== 0 && <>{t('crowdfunding.sheet.ofWhichBonus')} {money.amount(current.bonusEur)}</>}
                    {current.bonusEur !== 0 && current.penaltyEur !== 0 && ' · '}
                    {current.penaltyEur !== 0 && <>{t('crowdfunding.sheet.ofWhichPenalty')} {money.amount(current.penaltyEur)}</>}
                  </Text>
                )}
              </span>
            </MetadataListItem>
            {current.accruedInterestEur != null && (
              <MetadataListItem label={t('crowdfunding.manual.accrued')}>
                <span className="flex flex-col">
                  <span className="tabular-nums">{money.amount(current.accruedInterestEur)}</span>
                  <Text type="supporting" color="secondary">{t('crowdfunding.manual.accruedHint')}</Text>
                </span>
              </MetadataListItem>
            )}
          </MetadataList>
          <Text type="supporting" color="secondary">{t('crowdfunding.grossNote')}</Text>

          <section aria-labelledby="loan-schedule-heading">
            <Text id="loan-schedule-heading" weight="semibold" className="block">{t('crowdfunding.sheet.schedule')}</Text>
            {current.instalments.length === 0 ? (
              <Text type="supporting" color="secondary" className="mt-2 block">{t('crowdfunding.sheet.noSchedule')}</Text>
            ) : (
              <List density="compact" edge="outset" hasDividers className="mt-1">
                {current.instalments.map((line, i) => (
                  <ScheduleRow
                    key={`${i}-${line.number}-${line.dueOn}`}
                    line={line}
                    locale={locale}
                    capitalized={isCapitalizedInterest(line, today)}
                    onToggle={manual && (i === firstOwed || (i === lastPaid && line.dueOn != null && line.dueOn > tomorrow)) ? () => toggle(line) : undefined}
                    toggling={mutations.setPaid.isPending}
                  />
                ))}
              </List>
            )}
            {actionError && <Text color="inherit" role="alert" className="mt-2 block text-destructive">{actionError}</Text>}
          </section>
        </div>
      ) : isError ? (
        <Text color="secondary">{t('common.error')}</Text>
      ) : (
        <div className="flex flex-col gap-3" aria-busy>
          <Skeleton width={224} height={40} />
          <Skeleton height={220} />
        </div>
      )}
    </DetailPanel>
    {manual && current && (
      <>
        <ManualLoanDialog
          open={editing}
          onOpenChange={setEditing}
          initial={current}
          onSubmit={(data) => mutations.update.mutateAsync({ loanId: current.id, data })}
          loading={mutations.update.isPending}
        />
        <ConfirmDialog
          open={deleting}
          onOpenChange={(o) => { if (!mutations.remove.isPending) setDeleting(o) }}
          title={t('crowdfunding.manual.deleteTitle')}
          description={t('crowdfunding.manual.deleteConfirm', { name: current.name })}
          error={actionError ?? undefined}
          loading={mutations.remove.isPending}
          variant="destructive"
          onConfirm={async () => {
            try {
              await mutations.remove.mutateAsync(current.id)
              setDeleting(false)
              onClose()
            } catch (err) {
              setActionError(formatApiError(err, t))
            }
          }}
        />
      </>
    )}
    </>
  )
}

function ScheduleRow({ line, locale, capitalized, onToggle, toggling }: {
  line: CrowdfundingInstalment
  locale: string
  capitalized: boolean
  /** A loan entered by hand: marks this instalment paid, or back to owed. */
  onToggle?: () => void
  toggling?: boolean
}) {
  const { t } = useTranslation()
  const money = useMoney()
  // Our word for the instalment, not the platform's: late is the badge itself, and a past 0 € one
  // (LPB leaves an in-fine loan's interest scheduled) is capitalised interest. A line neither paid
  // nor scheduled (a cancelled one) keeps the platform's own word. Only a "Programmée" line can be
  // capitalised interest, as the API reads it; a line with no status reads "Upcoming".
  const status = line.status.trim()
  // "SCHEDULED" is a loan entered by hand's, as the API reads it beside LPB's word.
  const scheduled = ['programmée', 'scheduled'].includes(status.toLowerCase())
  const word = line.paid ? t('crowdfunding.instalment.paid')
    : scheduled && capitalized ? t('crowdfunding.sheet.capitalized')
      : scheduled || status === '' ? t('crowdfunding.instalment.scheduled') : status
  return (
    <ListItem
      label={
        <span className={cn('tabular-nums', !line.paid && 'text-muted-foreground')}>
          {line.number != null && <span className="mr-2 text-muted-foreground">{t('crowdfunding.sheet.number', { number: line.number })}</span>}
          {formatDate(line.paidOn ?? line.dueOn, locale)}
        </span>
      }
      description={
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
          {line.overdue ? <Badge variant="error" label={t('crowdfunding.late')} /> : <span>{word}</span>}
          {line.extended && <Badge variant="neutral" label={t('crowdfunding.sheet.extended')} />}
          {onToggle && (
            <Button
              label={t(line.paid ? 'crowdfunding.manual.markUnpaid' : 'crowdfunding.manual.markPaid')}
              variant="ghost"
              size="sm"
              onClick={onToggle}
              isDisabled={toggling}
            >
              {/* The row's left column is narrow on a phone: "Undo" beside "Paid" says enough, the
                  accessible name says what is undone. */}
              {line.paid ? t('crowdfunding.manual.undo') : undefined}
            </Button>
          )}
        </span>
      }
      endContent={
        <span className={cn('flex flex-col items-end gap-0.5', !line.paid && 'text-muted-foreground')}>
          {/* No amount given: due, its sum unknown, never a 0 € payment. */}
          <Text weight={line.paid ? 'medium' : undefined} hasTabularNumbers>{knownAmount(line) != null ? money.amount(knownAmount(line)!) : '\u2014'}</Text>
          {/* Each part as given: one the platform left out is unknown, never 0. */}
          {(line.capitalEur != null || line.interestEur != null) && (
            <Text type="supporting" color="secondary" hasTabularNumbers>
              {line.capitalEur != null ? money.amount(line.capitalEur) : '\u2014'} {t('crowdfunding.upcoming.capital')}
              {' · '}
              {line.interestEur != null ? money.amount(line.interestEur) : '\u2014'} {t('crowdfunding.upcoming.interest')}
            </Text>
          )}
        </span>
      }
    />
  )
}
