import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { DialogForm } from '@/components/shared/DialogForm'
import { useMoney } from '@/hooks/use-money'
import { formatApiError } from '@/lib/errors'
import type { PeerLoanFromTransactionRequest, Transaction } from '@/types/api'

interface CreatePeerLoanDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  transaction: Transaction | null
  /** Rejects with the API error, which the dialog says while it stays open for a retry. */
  onSubmit: (data: PeerLoanFromTransactionRequest) => Promise<void> | void
  loading?: boolean
}

/**
 * Starts a peer loan from an existing outgoing transaction. The transaction is linked
 * as the lending leg, so the money that already left the account is not counted twice.
 */
export function CreatePeerLoanDialog({ open, onOpenChange, transaction, onSubmit, loading }: CreatePeerLoanDialogProps) {
  return (
    <Dialog isOpen={open && !!transaction} onOpenChange={onOpenChange} width={480} padding={6} purpose="form">
      {/* Mounted while open only, so each opening starts from this transaction's label. */}
      {open && transaction && (
        <CreatePeerLoanForm transaction={transaction} onClose={() => onOpenChange(false)} onSubmit={onSubmit} loading={loading} />
      )}
    </Dialog>
  )
}

function CreatePeerLoanForm({
  transaction,
  onClose,
  onSubmit,
  loading,
}: {
  transaction: Transaction
  onClose: () => void
  onSubmit: CreatePeerLoanDialogProps['onSubmit']
  loading?: boolean
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const label = transaction.merchantLabel || transaction.description
  // The borrower is usually who the money went to: the label is the best first guess.
  const [beneficiary, setBeneficiary] = useState(label ?? '')
  // The name becomes the loan account's, held to the 100 characters an account name has.
  const [problem, setProblem] = useState<'missing' | 'tooLong' | null>(null)
  const [error, setError] = useState<string | null>(null)

  async function handleSubmit() {
    setError(null)
    const name = beneficiary.trim()
    if (!name || name.length > 100) {
      setProblem(name ? 'tooLong' : 'missing')
      return
    }
    try {
      await onSubmit({ transactionId: transaction.id, beneficiary: name })
      onClose()
    } catch (err) {
      setError(formatApiError(err, t))
    }
  }

  return (
    <DialogForm
      title={t('peerLoan.fromTransaction.title')}
      subtitle={`${label} · ${money.amount(Math.abs(transaction.amount))}`}
      onClose={onClose}
      onSubmit={handleSubmit}
      submitLabel={t('peerLoan.fromTransaction.confirm')}
      submitting={loading}
      error={error}
    >
      <Text type="supporting" color="secondary">{t('peerLoan.fromTransaction.description')}</Text>
      <TextInput
        label={t('peerLoan.fields.beneficiary')}
        description={t('peerLoan.fromTransaction.beneficiaryHint')}
        value={beneficiary}
        onChange={(next) => {
          setBeneficiary(next)
          setProblem(null)
        }}
        autoComplete="off"
        status={problem
          ? {
              type: 'error',
              message: problem === 'missing'
                ? t('peerLoan.fromTransaction.beneficiaryRequired')
                : t('accounts.form.nameTooLong'),
            }
          : undefined}
      />
    </DialogForm>
  )
}
