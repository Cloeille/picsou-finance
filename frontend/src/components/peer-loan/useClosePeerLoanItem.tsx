import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Archive } from '@phosphor-icons/react'
import { toast } from 'sonner'
import { Icon } from '@astryxdesign/core/Icon'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { useClosePeerLoan, usePeerLoan } from '@/features/peer-loans/hooks'
import { useMoney } from '@/hooks/use-money'
import { extractErrorMessage } from '@/lib/errors'

/**
 * "Close the loan", for the page's menu: a rare step that writes off what is left, beside
 * deleting the account rather than among the everyday buttons. Null while there is nothing to
 * close: terms not entered yet, or the loan already closed.
 */
export function useClosePeerLoanItem(accountId: number, enabled: boolean): { item: DropdownMenuOption | null; dialog: ReactNode } {
  const { t } = useTranslation()
  const money = useMoney()
  const { data } = usePeerLoan(accountId, enabled)
  const closeLoan = useClosePeerLoan(accountId)
  const [open, setOpen] = useState(false)

  if (!enabled || !data?.configured || data.closedAt) return { item: null, dialog: null }

  async function handleClose() {
    try {
      await closeLoan.mutateAsync(undefined)
      toast.success(t('peerLoan.closed'))
      setOpen(false)
    } catch (err) {
      toast.error(extractErrorMessage(err, t('common.error')))
    }
  }

  return {
    item: { label: t('peerLoan.actions.close'), icon: <Icon icon={Archive} />, onClick: () => setOpen(true) },
    dialog: (
      <ConfirmDialog
        open={open}
        onOpenChange={setOpen}
        title={t('peerLoan.close.title')}
        description={t('peerLoan.close.description', { amount: money.amount(data.principalRemaining) })}
        confirmLabel={t('peerLoan.close.confirm')}
        onConfirm={handleClose}
        loading={closeLoan.isPending}
      />
    ),
  }
}
