import { memo } from 'react'
import { useTranslation } from 'react-i18next'
import type { Transaction } from '@/types/api'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { MerchantAvatar } from '@/components/shared/MerchantAvatar'
import { cn } from '@/lib/utils'
import { isCorumLifeOperation, transactionDescription } from '@/lib/transactions'

interface TransactionRowProps {
  transaction: Transaction
  logoUrlFor?: (brandId: number | null | undefined) => string | null
  onClick?: (tx: Transaction) => void
  /** Alternating background index — pass the row index from the parent list. */
  index?: number
  /** The provider of the account every row belongs to, when the list shows one account only. */
  accountProvider?: string | null
  /** On an account's own page, every row is that account: its name under each one is noise. */
  hideAccount?: boolean
}

/**
 * One ledger row. A CORUM Life operation shows its own label even when a merchant label exists;
 * a budget-neutral row carries a badge to say it stays out of the budget: "in contract" for a
 * CORUM Life operation, "not in budget" for any other.
 */
export const TransactionRow = memo(function TransactionRow({ transaction: tx, logoUrlFor, onClick, index = 0, accountProvider, hideAccount = false }: TransactionRowProps) {
  const { t } = useTranslation()
  const corum = isCorumLifeOperation(tx, accountProvider)
  const label = corum
    ? transactionDescription(tx, t, accountProvider)
    : tx.merchantLabel || transactionDescription(tx, t, accountProvider)
  const badge = corum ? 'inContract' : 'notInBudget'
  return (
    <div
      role={onClick ? 'button' : undefined}
      tabIndex={onClick ? 0 : undefined}
      onClick={() => onClick?.(tx)}
      onKeyDown={(e) => {
        if (onClick && (e.key === 'Enter' || e.key === ' ')) {
          e.preventDefault()
          onClick(tx)
        }
      }}
      className={cn(
        'flex items-center justify-between rounded-xl px-4 py-3 transition-colors',
        onClick ? 'cursor-pointer hover:bg-muted/60' : 'hover:bg-muted/60',
        index % 2 === 0 ? 'bg-muted/20' : 'bg-transparent',
      )}
    >
      <div className="min-w-0 flex-1 flex items-center gap-3">
        <MerchantAvatar
          label={label}
          logoUrl={logoUrlFor?.(tx.merchantBrandId)}
          size="sm"
        />
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            {/* Two lines before it is cut: on a phone, one cut "Prélèvement American Express"
                to "Prélèvement Ame…", and a merchant must be read whole to be recognised. */}
            <p className="line-clamp-2 break-words text-sm font-medium">
              {label}
            </p>
            {tx.budgetNeutral && (
              <span
                title={t(`accounts.${badge}Hint`)}
                className="rounded-md bg-muted px-2 py-0.5 text-xs text-muted-foreground shrink-0"
              >
                {t(`accounts.${badge}`)}
              </span>
            )}
            {tx.isManual && (
              <span className="rounded-md bg-muted px-2 py-0.5 text-xs text-muted-foreground shrink-0">
                {t('accounts.manual')}
              </span>
            )}
          </div>
          {((!hideAccount && tx.accountName) || tx.category) && (
            <p className="text-xs text-muted-foreground py-0.5">
              {[hideAccount ? null : tx.accountName, tx.category].filter(Boolean).join(', ')}
            </p>
          )}
        </div>
      </div>
      <CurrencyDisplay
        value={tx.amount}
        currency={tx.nativeCurrency}
        showSign
        colorBySign="inflow"
        className="ml-4 shrink-0 text-base font-semibold tabular-nums text-foreground"
      />
    </div>
  )
})
