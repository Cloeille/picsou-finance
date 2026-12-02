import { useEffect, useRef, useState } from 'react'
import { NativeSelect } from '@/components/shared/NativeSelect'
import { useLocation, useNavigate } from 'react-router'
import { useTranslation } from 'react-i18next'
import { ArrowDownLeft, Coins, PencilSimple, Trash } from '@phosphor-icons/react'
import type { Category, Transaction } from '@/types/api'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { MerchantAvatar } from '@/components/shared/MerchantAvatar'
import { Button } from '@/components/ui/button'
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
} from '@/components/ui/sheet'
import { Separator } from '@/components/ui/separator'
import { useIsMobile } from '@/hooks/use-mobile'
import { buildBackState } from '@/lib/back-navigation'
import { formatApiError } from '@/lib/errors'
import { transactionDescription } from '@/lib/transactions'
import { formatLocalDate, localeFromLanguage } from '@/lib/utils'

interface TransactionDetailSheetProps {
  transaction: Transaction | null
  open: boolean
  onClose: () => void
  logoUrlFor?: (brandId: number | null | undefined) => string | null
  categories?: Category[]
  onCategorize?: (txId: number, categoryId: number) => void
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
 * One transaction in detail: a bottom sheet on mobile, a right side drawer elsewhere. Categorize
 * applies to synced rows only, edit and delete to manual rows only, and each shows only when the
 * caller passes its handler. The heading is the merchant label, else the displayed description.
 */
export function TransactionDetailSheet({
  transaction: tx,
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
  const navigate = useNavigate()
  const location = useLocation()
  const isMobile = useIsMobile()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [pendingCategoryId, setPendingCategoryId] = useState<number | ''>('')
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

  // Re-derive the pending category and reset transient confirmation state whenever `tx`,
  // `categories`, or `open` change, without discarding an in-progress edit on every re-render.
  const [derivedFrom, setDerivedFrom] = useState<{
    txId: number | null
    categoryId: number | null | undefined
    category: string | null | undefined
    categories: typeof categories
    open: boolean
  }>({
    txId: null,
    categoryId: undefined,
    category: undefined,
    categories: undefined,
    open: false,
  })
  const txId = tx?.id ?? null
  if (
    txId !== derivedFrom.txId ||
    tx?.categoryId !== derivedFrom.categoryId ||
    tx?.category !== derivedFrom.category ||
    categories !== derivedFrom.categories ||
    open !== derivedFrom.open
  ) {
    setDerivedFrom({ txId, categoryId: tx?.categoryId, category: tx?.category, categories, open })
    const match = tx && categories
      ? categories.find(c => (tx.categoryId != null && c.id === tx.categoryId) || c.name === tx.category)
      : undefined
    setPendingCategoryId(match ? match.id : '')
    if (!open || txId !== derivedFrom.txId) {
      setShowDeleteConfirm(false)
      setDeleting(false)
      setDeleteError(null)
    }
  }

  if (!tx) return null

  const label = tx.merchantLabel || transactionDescription(tx, t, accountProvider)
  // The category is editable on any transaction, manual or synced: the endpoint stamps
  // `category_manual`, so a re-sync or the categorizer never overwrites the choice.
  const canCategorize = !!onCategorize && !!categories
  const canStartLoan = !!onCreatePeerLoan && (canCreatePeerLoan ? canCreatePeerLoan(tx) : tx.amount < 0)
  const canAssign = !!onAssignRepayment && (canAssignRepayment ? canAssignRepayment(tx) : tx.amount > 0)

  function confirmCategory() {
    if (!tx || pendingCategoryId === '') return
    onCategorize!(tx.id, Number(pendingCategoryId))
    onClose()
  }

  const content = (
    <div className="space-y-4">
      {/* Header */}
      <div className="flex items-center gap-3">
        <MerchantAvatar
          label={label}
          logoUrl={logoUrlFor?.(tx.merchantBrandId)}
          size="md"
        />
        <div className="min-w-0 flex-1">
          <p className="font-semibold break-words">{label}</p>
          {tx.merchantLabel && tx.description !== tx.merchantLabel && (
            <p className="text-xs text-muted-foreground break-words">{tx.description}</p>
          )}
        </div>
      </div>

      <Separator />

      {/* Amount + date */}
      <div className="flex items-center justify-between">
        <CurrencyDisplay
          value={tx.amount}
          currency={tx.nativeCurrency}
          showSign
          colorBySign="inflow"
          className="text-xl font-bold"
        />
        <span className="text-sm text-muted-foreground">
          {formatLocalDate(tx.date, locale, { weekday: 'long' })}
        </span>
      </div>

      {/* Account */}
      {tx.accountName && (
        <div className="flex items-center justify-between text-sm">
          <span className="text-muted-foreground">{t('transactions.account')}</span>
          <span className="font-medium">{tx.accountName}</span>
        </div>
      )}

      {/* Category */}
      {canCategorize ? (
        <div className="space-y-2">
          <p className="text-sm text-muted-foreground">{t('accounts.changeCategory')}</p>
          <NativeSelect
            value={pendingCategoryId}
            onChange={(e) => setPendingCategoryId(e.target.value === '' ? '' : Number(e.target.value))}
            className="flex h-9 w-full rounded-md border border-input bg-transparent px-3 py-1 text-sm"
          >
            <option value="">{t('budget.categorize.selectCategory')}</option>
            {(categories ?? [])
              .filter(c => !c.archived)
              .map(c => (
                <option key={c.id} value={c.id}>{c.name}</option>
              ))}
          </NativeSelect>
          <div className="flex justify-end gap-2">
            <Button variant="outline" size="sm" onClick={onClose}>
              {t('common.cancel')}
            </Button>
            <Button size="sm" disabled={pendingCategoryId === ''} onClick={confirmCategory}>
              {t('common.confirm')}
            </Button>
          </div>
        </div>
      ) : tx.category ? (
        <div className="flex items-center justify-between text-sm">
          <span className="text-muted-foreground">{t('common.category')}</span>
          <span className="font-medium">{tx.category}</span>
        </div>
      ) : null}

      {/* A loan can start from the outflow itself: the transaction becomes the cash leg
          instead of being copied, so net worth stays neutral. */}
      {!tx.peerLoanLink && canStartLoan && (
        <>
          <Separator />
          <Button
            variant="outline"
            size="sm"
            className="w-full"
            onClick={() => { onCreatePeerLoan(tx); onClose() }}
          >
            <Coins className="size-3.5" aria-hidden="true" />
            {t('peerLoan.fromTransaction.action')}
          </Button>
        </>
      )}

      {!tx.peerLoanLink && canAssign && (
        <>
          <Separator />
          <Button
            variant="outline"
            size="sm"
            className="w-full"
            onClick={() => { onAssignRepayment!(tx); onClose() }}
          >
            <ArrowDownLeft className="size-3.5" aria-hidden="true" />
            {t('peerLoan.fromTransaction.assignAction')}
          </Button>
        </>
      )}

      {/* A linked transaction already belongs to a loan: the link actions could only
          fail, so the sheet points at the loan instead. */}
      {tx.peerLoanLink && (
        <>
          <Separator />
          <Button
            variant="outline"
            size="sm"
            className="w-full"
            onClick={() => {
              onClose()
              navigate(`/accounts/${tx.peerLoanLink!.accountId}`, { state: buildBackState(location) })
            }}
          >
            <Coins className="size-3.5" aria-hidden="true" />
            {t('peerLoan.linkedTransaction', { name: tx.peerLoanLink.accountName })}
          </Button>
        </>
      )}

      {/* Actions for manual transactions */}
      {tx.isManual && (onEdit || onDelete) && (
        <>
          <Separator />
          <div className="flex gap-2">
            {onEdit && (
              <Button variant="outline" size="sm" className="flex-1" onClick={() => { onEdit(tx); onClose() }}>
                <PencilSimple className="size-3.5" aria-hidden="true" />
                {t('common.edit')}
              </Button>
            )}
            {onDelete && (
              <Button
                variant="outline"
                size="sm"
                className="flex-1 text-destructive hover:text-destructive"
                onClick={() => {
                  setDeleteError(null)
                  setShowDeleteConfirm(true)
                }}
              >
                <Trash className="size-3.5" aria-hidden="true" />
                {t('common.delete')}
              </Button>
            )}
          </div>
        </>
      )}
    </div>
  )

  return (
    <>
      <Sheet
        open={open && !showDeleteConfirm}
        onOpenChange={(o) => { if (!o && !showDeleteConfirm) onClose() }}
      >
        <SheetContent
          side={isMobile ? 'bottom' : 'right'}
          size="sm"
          aria-describedby={undefined}
          className={isMobile ? 'px-4 pb-6 pt-4' : 'p-0'}
        >
          {isMobile ? (
            <>
              <SheetHeader className="mb-4 p-0 pr-8">
                <SheetTitle>{t('transactions.detail')}</SheetTitle>
              </SheetHeader>
              {content}
            </>
          ) : (
            <div className="space-y-4 p-6">
              <SheetHeader className="p-0 pr-8">
                <SheetTitle>{t('transactions.detail')}</SheetTitle>
              </SheetHeader>
              {content}
            </div>
          )}
        </SheetContent>
      </Sheet>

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
