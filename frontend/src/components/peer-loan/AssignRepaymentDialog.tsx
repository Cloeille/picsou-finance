import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { DialogForm } from '@/components/shared/DialogForm'
import { useMoney } from '@/hooks/use-money'
import { formatApiError } from '@/lib/errors'
import type { PeerLoanOpen, PeerLoanRepaymentFromTransactionRequest, Transaction } from '@/types/api'

interface AssignRepaymentDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  transaction: Transaction | null
  loans: PeerLoanOpen[]
  /** Rejects with the API error, which the dialog says while it stays open for a retry. */
  onSubmit: (accountId: number, data: PeerLoanRepaymentFromTransactionRequest) => Promise<void> | void
  loading?: boolean
}

/**
 * Assigns an incoming transaction to an open loan. The transaction becomes the
 * repayment's cash leg, so no second row is written on a synced account.
 */
export function AssignRepaymentDialog({ open, onOpenChange, transaction, loans, onSubmit, loading }: AssignRepaymentDialogProps) {
  return (
    <Dialog isOpen={open && !!transaction} onOpenChange={onOpenChange} width={480} padding={6} purpose="form">
      {/* Mounted while open only, so each opening starts with no loan picked. */}
      {open && transaction && (
        <AssignRepaymentForm
          transaction={transaction}
          loans={loans}
          onClose={() => onOpenChange(false)}
          onSubmit={onSubmit}
          loading={loading}
        />
      )}
    </Dialog>
  )
}

function AssignRepaymentForm({
  transaction,
  loans,
  onClose,
  onSubmit,
  loading,
}: {
  transaction: Transaction
  loans: PeerLoanOpen[]
  onClose: () => void
  onSubmit: AssignRepaymentDialogProps['onSubmit']
  loading?: boolean
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const [loanId, setLoanId] = useState<string | undefined>(undefined)
  const [missing, setMissing] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const hasLoans = loans.length > 0

  async function handleSubmit() {
    setError(null)
    if (!loanId) {
      setMissing(true)
      return
    }
    try {
      await onSubmit(Number(loanId), { transactionId: transaction.id })
      onClose()
    } catch (err) {
      setError(formatApiError(err, t))
    }
  }

  return (
    <DialogForm
      title={t('peerLoan.assignRepayment.title')}
      subtitle={`${transaction.merchantLabel || transaction.description} · ${money.amount(Math.abs(transaction.amount))}`}
      onClose={onClose}
      onSubmit={handleSubmit}
      submitLabel={t('peerLoan.assignRepayment.confirm')}
      submitting={loading}
      canSubmit={hasLoans}
      error={error}
    >
      <Text type="supporting" color="secondary">{t('peerLoan.assignRepayment.description')}</Text>
      <Selector
        label={t('peerLoan.assignRepayment.loan')}
        placeholder={t('peerLoan.assignRepayment.selectLoan')}
        // Each loan with what is still owed on it, the figure a repayment is weighed against.
        options={loans.map((loan) => ({
          value: String(loan.accountId),
          label: loan.name,
          description: t('peerLoan.assignRepayment.remaining', { amount: money.amount(loan.remaining) }),
        }))}
        value={loanId}
        onChange={(next) => {
          setLoanId(next)
          setMissing(false)
        }}
        isDisabled={!hasLoans}
        disabledMessage={t('peerLoan.assignRepayment.noLoans')}
        description={hasLoans ? t('peerLoan.repaymentHint.single') : t('peerLoan.assignRepayment.noLoans')}
        presentation="adaptive"
        width="100%"
        status={missing ? { type: 'error', message: t('peerLoan.assignRepayment.loanRequired') } : undefined}
      />
    </DialogForm>
  )
}
