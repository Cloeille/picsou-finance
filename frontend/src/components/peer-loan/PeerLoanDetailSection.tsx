import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { PencilSimple, Plus, Trash } from '@phosphor-icons/react'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { Link } from '@astryxdesign/core/Link'
import { List, ListItem } from '@astryxdesign/core/List'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { Text } from '@astryxdesign/core/Text'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { useMoney } from '@/hooks/use-money'
import { useWidthTier } from '@/hooks/use-width-tier'
import { useAccounts } from '@/features/accounts/hooks'
import {
  useAddPeerLoanRepayment,
  useDeletePeerLoanRepayment,
  usePeerLoan,
  useSavePeerLoanTerms,
  useUpdatePeerLoanRepayment,
} from '@/features/peer-loans/hooks'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ValueChart, type ValuePoint } from '@/components/shared/ValueChart'
import { loanDuration } from '@/components/loan/loan-duration'
import { extractErrorMessage } from '@/lib/errors'
import { formatDate, formatLocalDate, formatPercent, localeFromLanguage, toDate } from '@/lib/utils'
import { CASH_ACCOUNT_TYPES } from '@/lib/constants'
import { PeerLoanTermsDialog } from './PeerLoanTermsDialog'
import { PeerLoanRepaymentDialog } from './PeerLoanRepaymentDialog'
import type {
  PeerLoanDetail,
  PeerLoanRepayment,
  PeerLoanRepaymentRequest,
  PeerLoanTermsRequest,
} from '@/types/api'

interface PeerLoanDetailSectionProps {
  accountId: number
  /** Today, injected so the curve's "Today" and its tests agree. */
  now: Date
}

/**
 * What deleting a row does depends on its cash leg: Picsou's own movement goes with it, a
 * linked transaction only loses its link and stays where it is, and a row with no cash leg
 * touches no cash account at all. A response without the flags keeps the original wording.
 */
function deleteDescriptionKey(repayment: PeerLoanRepayment | null): string {
  if (repayment?.hasCashLeg === false) return 'peerLoan.deleteRepayment.descriptionNoCashLeg'
  if (repayment?.hasCashLeg && repayment.cashLegOwned === false) {
    return 'peerLoan.deleteRepayment.descriptionLinked'
  }
  return 'peerLoan.deleteRepayment.description'
}

/**
 * Under a loan to a relative's summary: the capital left over time against the plan, the terms
 * agreed, and the repayments. The figures sit once, in the summary above; this used to repeat
 * them in two grids of boxes, the second labelling what was still owed "repaid to date". No
 * risk score anywhere: the numbers are events, not predictions.
 */
export function PeerLoanDetailSection({ accountId, now }: PeerLoanDetailSectionProps) {
  const { t } = useTranslation()
  const { data, isError } = usePeerLoan(accountId)
  const { data: accounts } = useAccounts()
  const saveTerms = useSavePeerLoanTerms(accountId)
  const [termsOpen, setTermsOpen] = useState(false)

  // The page holds the skeleton while the loan loads, as it does for a bank loan's schedule.
  if (isError || !data) return null

  // The linked account is the cash counterpart of the asset swap. Offering only
  // spendable accounts keeps a loan from being pointed at a holding or another loan.
  const cashAccounts = (accounts ?? []).filter(account =>
    account.id !== accountId && CASH_ACCOUNT_TYPES.includes(account.type),
  )

  // A refusal rejects into the dialog, which says it and stays open.
  async function handleSaveTerms(values: PeerLoanTermsRequest) {
    await saveTerms.mutateAsync(values)
    toast.success(t('peerLoan.saved'))
  }

  return (
    <>
      {data.configured ? (
        <>
          <CurveCard loan={data} now={now} />
          <TermsCard loan={data} onEdit={() => setTermsOpen(true)} />
          <RepaymentsCard loan={data} accountId={accountId} />
        </>
      ) : (
        // A loan created without its terms: nothing to show until they are entered.
        <Card padding={5}>
          <div className="flex flex-col items-start gap-3">
            <Heading level={2}>{t('peerLoan.terms')}</Heading>
            <Text type="supporting" color="secondary">{t('peerLoan.setupHint')}</Text>
            <Button label={t('peerLoan.configure')} variant="primary" onClick={() => setTermsOpen(true)} />
          </div>
        </Card>
      )}

      <PeerLoanTermsDialog
        open={termsOpen}
        onOpenChange={setTermsOpen}
        initial={data}
        cashAccounts={cashAccounts}
        onSubmit={handleSaveTerms}
        loading={saveTerms.isPending}
      />
    </>
  )
}

/**
 * The capital left, from the lending date to the planned end: solid up to today, from the
 * ledger, then the plan alone, dashed. A repayment moves it on its date, so it steps.
 */
function CurveCard({ loan, now }: { loan: PeerLoanDetail; now: Date }) {
  const { t } = useTranslation()
  const hasPlan = loan.curve.some((point) => point.scheduled != null)
  const points = useMemo<ValuePoint[]>(() => {
    const today = now.getTime()
    return loan.curve.map((point) => {
      const time = toDate(point.date).getTime()
      // The server carries the last known capital into the months to come: what has not been
      // repaid yet is not a fact, and a flat line would read as one.
      return { t: time, total: time <= today ? point.actual : null, plan: point.scheduled ?? null }
    })
  }, [loan.curve, now])

  if (points.length < 2) return null
  const last = points.at(-1)!.t
  const marker = now.getTime() > points[0]!.t && now.getTime() < last
    ? { t: now.getTime(), label: t('debt.today') }
    : undefined

  return (
    <Card padding={5}>
      <div className="flex flex-col gap-4">
        <Heading level={2}>{t('peerLoan.curve.title')}</Heading>
        <ValueChart
          points={points}
          label={t('accounts.stillOwed')}
          planLabel={hasPlan ? t('peerLoan.curve.planned') : undefined}
          marker={marker}
          stepped
        />
      </div>
    </Card>
  )
}

/** What was agreed: the sum, the dates, the rate, the plan, and where the money moves. */
function TermsCard({ loan, onEdit }: { loan: PeerLoanDetail; onEdit: () => void }) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  // Two columns on a phone, three wider, as a bank loan's terms.
  const [measure, tier] = useWidthTier<HTMLDivElement>()
  const rate = loan.annualRate != null && loan.annualRate > 0
    // As agreed: a monthly rate reads monthly.
    ? formatPercent(
      loan.ratePeriod === 'MONTHLY' ? loan.annualRate * 100 / 12 : loan.annualRate * 100,
      { fractionDigits: 2 },
      locale,
    )
    : null
  const hasPlan = loan.plannedMonthlyAmount != null || loan.plannedMonths != null

  return (
    <Card padding={5}>
      <div className="flex flex-col gap-4">
        <div className="flex items-center justify-between gap-3">
          <Heading level={2}>{t('peerLoan.terms')}</Heading>
          {/* A closed loan's terms are history: reopening it goes through its write-off. */}
          {!loan.closedAt && (
            <Button
              label={t('peerLoan.editTerms')}
              variant="ghost"
              size="sm"
              icon={<Icon icon={PencilSimple} />}
              onClick={onEdit}
            >
              {t('common.edit')}
            </Button>
          )}
        </div>
        <MetadataList ref={measure} columns={tier === 'narrow' ? 2 : 3}>
          <MetadataListItem label={t('peerLoan.fields.principal')}>{money.amount(loan.principal)}</MetadataListItem>
          {loan.lentAt && (
            <MetadataListItem label={t('peerLoan.fields.lentAt')}>{formatDate(loan.lentAt, locale)}</MetadataListItem>
          )}
          {loan.expectedBack && (
            <MetadataListItem label={t('peerLoan.fields.expectedBack')}>{formatDate(loan.expectedBack, locale)}</MetadataListItem>
          )}
          {rate && (
            <MetadataListItem label={t(loan.ratePeriod === 'MONTHLY' ? 'peerLoan.fields.rateMonthly' : 'peerLoan.fields.rateAnnual')}>
              {rate}
            </MetadataListItem>
          )}
          {loan.plannedMonthlyAmount != null && (
            <MetadataListItem label={t('peerLoan.fields.plannedMonthly')}>{money.amount(loan.plannedMonthlyAmount)}</MetadataListItem>
          )}
          {loan.plannedMonths != null && loan.plannedMonths > 0 && (
            <MetadataListItem label={t('peerLoan.curve.plannedDuration')}>{loanDuration(loan.plannedMonths, t)}</MetadataListItem>
          )}
          {loan.plannedInterest != null && loan.plannedInterest > 0 && (
            <MetadataListItem label={t('peerLoan.forecast.plannedInterest')}>{money.amount(loan.plannedInterest)}</MetadataListItem>
          )}
          {/* Names, often long: each on a row of its own rather than wrapped into a column. */}
          {loan.linkedAccountId != null && loan.linkedAccountName && (
            <MetadataListItem label={t('peerLoan.fields.linkedAccount')} className="col-span-full">
              <Link href={`/accounts/${loan.linkedAccountId}`}>{loan.linkedAccountName}</Link>
            </MetadataListItem>
          )}
          {loan.note && (
            <MetadataListItem label={t('peerLoan.fields.note')} className="col-span-full">{loan.note}</MetadataListItem>
          )}
        </MetadataList>
        {!loan.linkedAccountId && (
          <Text type="supporting" color="secondary">{t('peerLoan.cashflowHint')}</Text>
        )}
        {!hasPlan && !loan.closedAt && (
          <Text type="supporting" color="secondary">{t('peerLoan.noPlan')}</Text>
        )}
      </div>
    </Card>
  )
}

/** The dated repayments, newest first, each with its own menu; adding one is the page's main action. */
function RepaymentsCard({ loan, accountId }: { loan: PeerLoanDetail; accountId: number }) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const addRepayment = useAddPeerLoanRepayment(accountId)
  const updateRepayment = useUpdatePeerLoanRepayment(accountId)
  const deleteRepayment = useDeletePeerLoanRepayment(accountId)
  const [repaymentOpen, setRepaymentOpen] = useState(false)
  const [editingRepayment, setEditingRepayment] = useState<PeerLoanRepayment | null>(null)
  const [deletingRepayment, setDeletingRepayment] = useState<PeerLoanRepayment | null>(null)

  const failure = (err: unknown) => toast.error(extractErrorMessage(err, t('common.error')))

  // A refusal rejects into the dialog, which says it and stays open.
  async function handleRepayment(values: PeerLoanRepaymentRequest) {
    if (editingRepayment) {
      await updateRepayment.mutateAsync({ repaymentId: editingRepayment.id, data: values })
    } else {
      await addRepayment.mutateAsync(values)
    }
    toast.success(t('peerLoan.repaymentSaved'))
    setEditingRepayment(null)
  }

  async function handleDeleteRepayment() {
    if (!deletingRepayment) return
    try {
      await deleteRepayment.mutateAsync(deletingRepayment.id)
      toast.success(t('peerLoan.repaymentDeleted'))
      setDeletingRepayment(null)
    } catch (err) {
      failure(err)
    }
  }

  const ledger = [...loan.repayments].reverse()
  const actionsFor = (repayment: PeerLoanRepayment): DropdownMenuOption[] => [
    // The server refuses to edit a row linked to an existing transaction (delete it and assign the
    // transaction again) and a write-off (recorded by closing the loan): no edit is offered for them.
    ...(!loan.closedAt && repayment.kind !== 'WRITE_OFF' && !(repayment.hasCashLeg && repayment.cashLegOwned === false)
      ? [{
          label: t('common.edit'),
          icon: <Icon icon={PencilSimple} />,
          onClick: () => { setEditingRepayment(repayment); setRepaymentOpen(true) },
        }]
      : []),
    // Deletion stays available after closure: a loan auto-closed by its final repayment has no
    // write-off, and the member must still be able to fix it.
    {
      label: t('common.delete'),
      icon: <Icon icon={Trash} />,
      variant: 'destructive' as const,
      onClick: () => setDeletingRepayment(repayment),
    },
  ]

  return (
    <Card padding={5}>
      <List
        density="compact"
        edge="outset"
        hasDividers
        header={
          <div className="flex items-center justify-between gap-3">
            <Heading level={2}>{t('peerLoan.repaymentsTitle')}</Heading>
            {!loan.closedAt && (
              // "Ajouter" under "Remboursements" says enough, and fits a phone beside the title;
              // the accessible name says what is added.
              <Button
                label={t('peerLoan.addRepayment')}
                variant="primary"
                size="sm"
                icon={<Icon icon={Plus} />}
                onClick={() => { setEditingRepayment(null); setRepaymentOpen(true) }}
              >
                {t('common.add')}
              </Button>
            )}
          </div>
        }
      >
        {ledger.map(repayment => {
          // 'Closure write-off' is PeerLoanService.CLOSURE_NOTE, the note the backend stores on the
          // write-off it creates when a loan is closed: shown in the reader's language instead.
          const noteText = repayment.kind === 'WRITE_OFF' && repayment.note === 'Closure write-off'
            ? t('peerLoan.ledger.closureWriteOffNote')
            : repayment.note
          // What the row is, the member's note and a missing cash movement, one a line: joined by
          // « · » with the interest, a row read as a run of four. The interest part qualifies the
          // amount, so it sits under it.
          const lines = [
            t(`peerLoan.kinds.${repayment.kind}`),
            noteText,
            repayment.hasCashLeg === false ? t('peerLoan.ledger.noCashLeg') : null,
          ].filter((line): line is string => line != null && line !== '')
          const interest = repayment.interestPart != null && repayment.interestPart > 0
            ? t('peerLoan.ledger.interestPart', { amount: money.amount(repayment.interestPart) })
            : null
          return (
            <ListItem
              key={repayment.id}
              label={formatLocalDate(repayment.paidOn, locale)}
              // A node, not a string: Astryx cuts a string to one line.
              description={<span className="flex flex-col">{lines.map((line) => <span key={line}>{line}</span>)}</span>}
              endContent={
                <div className="flex items-center gap-2">
                  <span className="flex flex-col items-end gap-0.5">
                    {/* A write-off is money that will not come back: the one amount of the list that lowers the loan without paying it. */}
                    <CurrencyDisplay
                      value={repayment.kind === 'WRITE_OFF' ? -Math.abs(repayment.amount) : repayment.amount}
                      showSign
                      colorBySign
                      className="font-medium tabular-nums"
                    />
                    {interest && <Text type="supporting" color="secondary">{interest}</Text>}
                  </span>
                  <MoreMenu
                    label={t('common.actions')}
                    size="sm"
                    items={actionsFor(repayment)}
                    alignment="end"
                    presentation="adaptive"
                  />
                </div>
              }
            />
          )
        })}
      </List>
      {ledger.length === 0 && (
        <Text type="supporting" color="secondary" className="block">{t('peerLoan.empty')}</Text>
      )}

      <PeerLoanRepaymentDialog
        open={repaymentOpen}
        onOpenChange={(open) => {
          setRepaymentOpen(open)
          if (!open) setEditingRepayment(null)
        }}
        initial={editingRepayment}
        accruedInterest={loan.interestAccrued}
        remainingDue={loan.principalRemaining + loan.interestAccrued}
        linkedAccountName={loan.linkedAccountName}
        onSubmit={handleRepayment}
        loading={addRepayment.isPending || updateRepayment.isPending}
      />

      <ConfirmDialog
        open={deletingRepayment != null}
        onOpenChange={(open) => { if (!open) setDeletingRepayment(null) }}
        title={t('peerLoan.deleteRepayment.title')}
        description={t(deleteDescriptionKey(deletingRepayment), {
          amount: money.amount(deletingRepayment?.amount ?? 0),
        })}
        confirmLabel={t('peerLoan.deleteRepayment.confirm')}
        onConfirm={handleDeleteRepayment}
        loading={deleteRepayment.isPending}
      />
    </Card>
  )
}
