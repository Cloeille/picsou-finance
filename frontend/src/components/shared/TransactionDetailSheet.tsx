import { useEffect, useMemo, useRef, useState } from 'react'
import { useLocation, useNavigate } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { Text } from '@astryxdesign/core/Text'
import { ArrowDownLeft, Coins, PencilSimple, Trash } from '@phosphor-icons/react'
import type { Category, Transaction } from '@/types/api'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { DetailPanel } from '@/components/shared/DetailPanel'
import { MerchantAvatar } from '@/components/shared/MerchantAvatar'
import { buildBackState } from '@/lib/back-navigation'
import { formatApiError } from '@/lib/errors'
import { transactionDescription } from '@/lib/transactions'
import { formatLocalDate, localeFromLanguage } from '@/lib/utils'
import { CategoryPicker } from '@/pages/budget/CategoryPicker'
import { categoryIdOf, categoryNameOf, categoryOptions } from '@/pages/budget/operations'

interface TransactionDetailSheetProps {
  transaction: Transaction | null
  open: boolean
  onClose: () => void
  logoUrlFor?: (brandId: number | null | undefined) => string | null
  categories?: Category[]
  /** Files the operation at once; the caller says where it went and offers Undo. */
  onCategorize?: (tx: Transaction, categoryId: number) => void
  onCreatePeerLoan?: (tx: Transaction) => void
  /** Whether this row can start a loan; defaults to "any outgoing movement". */
  canCreatePeerLoan?: (tx: Transaction) => boolean
  onAssignRepayment?: (tx: Transaction) => void
  /** Whether this row can repay a loan; defaults to "any incoming movement". */
  canAssignRepayment?: (tx: Transaction) => boolean
  onEdit?: (tx: Transaction) => void
  onDelete?: (txId: number) => void | Promise<unknown>
  /** The provider of the transaction's account, when the caller knows it. */
  accountProvider?: string | null
}

/**
 * One operation in detail (`DetailPanel`: a drawer at the side, a sheet on a phone), headed by its
 * name with the bank's own wording under it. Its category is chosen in place and applies at once,
 * as everywhere else in the app: the caller's notice offers Undo, so nothing asks to confirm. Edit
 * and delete apply to manual rows only, and each action shows only when the caller passes its
 * handler.
 */
export function TransactionDetailSheet({
  transaction,
  open,
  onClose,
  logoUrlFor,
  categories,
  onCategorize,
  onCreatePeerLoan,
  canCreatePeerLoan,
  onAssignRepayment,
  canAssignRepayment,
  onEdit,
  onDelete,
  accountProvider,
}: TransactionDetailSheetProps) {
  const { t, i18n } = useTranslation()
  // The last operation shown stays drawn while the panel slides out, once the caller let it go.
  const [kept, setKept] = useState(transaction)
  if (transaction && transaction !== kept) setKept(transaction)
  const tx = transaction ?? kept
  const navigate = useNavigate()
  const location = useLocation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const [deleteError, setDeleteError] = useState<string | null>(null)

  const activeTxIdRef = useRef<number | null>(null)
  useEffect(() => {
    activeTxIdRef.current = open && tx ? tx.id : null
    return () => {
      activeTxIdRef.current = null
    }
  }, [open, tx])

  // Reset the delete confirmation whenever another operation is shown or the panel closes,
  // adjusting state during render rather than in an effect.
  const txId = tx?.id ?? null
  const [shownFor, setShownFor] = useState<{ txId: number | null; open: boolean }>({ txId: null, open: false })
  if (txId !== shownFor.txId || open !== shownFor.open) {
    setShownFor({ txId, open })
    setShowDeleteConfirm(false)
    setDeleting(false)
    setDeleteError(null)
  }

  const options = useMemo(() => categoryOptions(categories, t), [categories, t])

  if (!tx) return null

  const label = tx.merchantLabel || transactionDescription(tx, t, accountProvider)
  // The category is editable on any transaction, manual or synced: the endpoint stamps
  // `category_manual`, so a re-sync or the categorizer never overwrites the choice.
  const canCategorize = !!onCategorize && !!categories
  const canStartLoan = !!onCreatePeerLoan && (canCreatePeerLoan ? canCreatePeerLoan(tx) : tx.amount < 0)
  const canAssign = !!onAssignRepayment && (canAssignRepayment ? canAssignRepayment(tx) : tx.amount > 0)

  const facts = Number(!!tx.accountName) + Number(!canCategorize && !!tx.category)
  const currentId = categoryIdOf(tx, categories)
  const currentName = categoryNameOf(tx, categories)
  const loanAction = (icon: typeof Coins, label: string, onClick: () => void) => (
    <Button label={label} variant="secondary" icon={<Icon icon={icon} />} onClick={onClick} className="w-full" />
  )

  const content = (
    <div className="flex min-w-0 flex-col gap-6">
      {/* The merchant's picture beside the amount, not in the header: there it would hang from the
          row's top while the title centres on the close button. */}
      <div className="flex items-center gap-3">
        <MerchantAvatar label={label} logoUrl={logoUrlFor?.(tx.merchantBrandId)} size="lg" />
        <div className="flex min-w-0 flex-col">
          <Text type="display-3" weight="semibold" hasTabularNumbers>
            <CurrencyDisplay value={tx.amount} currency={tx.nativeCurrency} showSign colorBySign="inflow" />
          </Text>
          <Text color="secondary">{formatLocalDate(tx.date, locale, { weekday: 'long' })}</Text>
        </div>
      </div>

      {facts > 0 && (
        // One fact takes the whole width: half of a narrow sheet would wrap an account's name.
        <MetadataList columns={facts} label={{ position: 'top' }}>
          {tx.accountName && <MetadataListItem label={t('transactions.account')}>{tx.accountName}</MetadataListItem>}
          {!canCategorize && tx.category && (
            <MetadataListItem label={t('common.category')}>{tx.category}</MetadataListItem>
          )}
        </MetadataList>
      )}

      {canCategorize && (
        <div className="flex min-w-0 flex-col gap-2">
          <Text type="label" color="secondary" aria-hidden>{t('common.category')}</Text>
          <CategoryPicker
            appearance="field"
            label={t('budget.operations.categoryOf', { label })}
            value={currentId != null ? String(currentId) : undefined}
            shown={currentName ?? t('budget.categorize.selectCategory')}
            isEmpty={currentName == null}
            options={options}
            onChange={(id) => { onCategorize!(tx, Number(id)); onClose() }}
          />
        </div>
      )}

      {/* A loan can start from the outflow itself: the transaction becomes the cash leg instead of
          being copied, so net worth stays neutral. A linked transaction already belongs to a loan:
          the link actions could only fail, so the panel points at the loan instead. */}
      {!tx.peerLoanLink && canStartLoan &&
        loanAction(Coins, t('peerLoan.fromTransaction.action'), () => { onCreatePeerLoan(tx); onClose() })}
      {!tx.peerLoanLink && canAssign &&
        loanAction(ArrowDownLeft, t('peerLoan.fromTransaction.assignAction'), () => { onAssignRepayment!(tx); onClose() })}
      {tx.peerLoanLink &&
        loanAction(Coins, t('peerLoan.linkedTransaction', { name: tx.peerLoanLink.accountName }), () => {
          onClose()
          navigate(`/accounts/${tx.peerLoanLink!.accountId}`, { state: buildBackState(location) })
        })}
    </div>
  )

  const manualActions = tx.isManual && (onEdit || onDelete) ? (
    <div className="grid auto-cols-fr grid-flow-col gap-3">
      {onEdit && (
        <Button
          label={t('common.edit')}
          variant="secondary"
          icon={<Icon icon={PencilSimple} />}
          onClick={() => { onEdit(tx); onClose() }}
          className="picsou-touch-hit"
        />
      )}
      {onDelete && (
        <Button
          label={t('common.delete')}
          variant="destructive"
          icon={<Icon icon={Trash} />}
          onClick={() => { setDeleteError(null); setShowDeleteConfirm(true) }}
          className="picsou-touch-hit"
        />
      )}
    </div>
  ) : undefined

  return (
    <>
      <DetailPanel
        isOpen={open}
        onClose={onClose}
        title={label}
        subtitle={tx.merchantLabel && tx.description !== tx.merchantLabel ? tx.description : undefined}
        footer={manualActions}
      >
        {content}
      </DetailPanel>

      {onDelete && (
        <ConfirmDialog
          open={open && showDeleteConfirm}
          onOpenChange={(o) => {
            if (!deleting) {
              setShowDeleteConfirm(o)
              if (!o) setDeleteError(null)
            }
          }}
          title={t('transactions.deleteTitle')}
          description={t('transactions.deleteConfirm')}
          error={deleteError ?? undefined}
          loading={deleting}
          variant="destructive"
          onConfirm={async () => {
            const targetId = tx.id
            setDeleteError(null)
            setDeleting(true)
            try {
              await onDelete(targetId)
              if (activeTxIdRef.current === targetId) {
                setShowDeleteConfirm(false)
                onClose()
              }
            } catch (err) {
              if (activeTxIdRef.current === targetId) {
                setDeleteError(formatApiError(err, t))
              }
            } finally {
              if (activeTxIdRef.current === targetId) {
                setDeleting(false)
              }
            }
          }}
        />
      )}
    </>
  )
}
