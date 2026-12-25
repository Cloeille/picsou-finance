import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { useHoldingsWithLivePrices } from '@/features/accounts/hooks'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { useMoney } from '@/hooks/use-money'
import {
  allocatedTotal,
  draftAmount,
  splitEqually,
  type AllocationDraft,
} from './plan-math'
import { lineCodeOrName, shownTicker } from '@/lib/line-code'

interface AllocationPickerProps {
  /** The funded account, or null while none is picked. */
  accountId: number | null
  monthlyAmount: number
  allocations: AllocationDraft[]
  onChange: (next: AllocationDraft[]) => void
  /** Whether a ticked line still missing its amount says so: once Save has been pressed. */
  showMissing: boolean
}

/**
 * Splits a recurring plan's monthly amount across positions the funded account already holds.
 *
 * The list is the account's own holdings rather than a free-text field: the backend refuses a
 * ticker the account does not hold, so offering one would be offering a request that cannot
 * succeed. It also means the member never types a ticker, which is where the mistakes are.
 *
 * A partial split is legal — the remainder reads as unallocated — but an over-allocation is not,
 * and the line below says so in the destructive colour before the Save button refuses. The 422
 * behind it stays the authority; this is just the earlier, kinder version of the same answer. A
 * ticked line with no amount says so under its own field once Save is pressed: at the moment the
 * box is ticked, its empty field is the next thing to fill, not a mistake.
 */
export function AllocationPicker({
  accountId,
  monthlyAmount,
  allocations,
  onChange,
  showMissing,
}: AllocationPickerProps) {
  const { t } = useTranslation()
  const money = useMoney()
  // Whole euros stay whole: a split of 300 reads "150 €", while 100 / 3 keeps its cents.
  const amount = (value: number) =>
    money.amount(value, undefined, Number.isInteger(Math.round(value * 100) / 100) ? { maximumFractionDigits: 0 } : undefined)
  // `enabled: !!id` inside the hook covers the no-account-yet case; 0 is never a real id.
  const { data: holdings, isLoading } = useHoldingsWithLivePrices(accountId ?? 0)

  const allocated = allocatedTotal(allocations)
  const remainder = monthlyAmount - allocated
  const over = remainder < -0.005

  const toggle = (ticker: string) => {
    const existing = allocations.find((a) => a.ticker === ticker)
    onChange(
      existing
        ? allocations.filter((a) => a.ticker !== ticker)
        : [...allocations, { ticker, amount: '' }],
    )
  }

  const setAmount = (ticker: string, value: string) =>
    onChange(allocations.map((a) => (a.ticker === ticker ? { ...a, amount: value } : a)))

  return (
    <section className="flex flex-col gap-3" aria-labelledby="goal-allocation-title">
      <div className="flex flex-wrap items-start justify-between gap-x-3 gap-y-2">
        <div className="flex min-w-0 flex-col gap-0.5">
          <Text weight="medium" color="secondary" id="goal-allocation-title">{t('goals.allocation.title')}</Text>
          <Text type="supporting" color="secondary">{t('goals.allocation.hint')}</Text>
        </div>
        {allocations.length > 0 && monthlyAmount > 0 && (
          <Button
            label={t('goals.allocation.splitEqually')}
            variant="secondary"
            size="sm"
            onClick={() => onChange(splitEqually(allocations, monthlyAmount))}
          />
        )}
      </div>

      {accountId == null ? (
        <Text color="secondary">{t('goals.allocation.pickAccountFirst')}</Text>
      ) : isLoading ? (
        <Skeleton height={40} />
      ) : !holdings || holdings.length === 0 ? (
        <Text color="secondary">{t('goals.allocation.noHoldings')}</Text>
      ) : (
        <>
          <ul className="flex flex-col divide-y divide-border">
            {holdings.map((h) => {
              const line = allocations.find((a) => a.ticker === h.ticker)
              const lineMissing = showMissing && line != null && draftAmount(line.amount) <= 0
              return (
                // The amount sits beside its position from 640 px, under it below.
                <li key={h.ticker} className="flex flex-col gap-2 py-2 sm:flex-row sm:items-start sm:justify-between sm:gap-3">
                  <CheckboxInput
                    label={lineCodeOrName(h.ticker, h.name)}
                    description={h.name && h.name !== h.ticker && shownTicker(h.ticker) ? h.name : undefined}
                    value={line != null}
                    onChange={() => toggle(h.ticker)}
                    className="min-w-0"
                  />
                  {line && (
                    <PrivateAmountField
                      label={t('goals.allocation.amountFor', { ticker: lineCodeOrName(h.ticker, h.name) })}
                      isLabelHidden
                      value={line.amount}
                      onChange={(value) => setAmount(h.ticker, value)}
                      status={lineMissing ? { type: 'error', message: t('goals.allocation.lineMissing') } : undefined}
                      width="100%"
                      containerClassName="sm:w-40 sm:shrink-0"
                    />
                  )}
                </li>
              )
            })}
          </ul>

          {/* Nothing typed on either side yet: no total to report, and "all split" would be false. */}
          {allocations.length > 0 && (monthlyAmount > 0 || allocated > 0) && (
            <Text role="status" color={over ? 'inherit' : 'secondary'} className={over ? 'text-destructive' : undefined}>
              {over
                ? t('goals.allocation.summaryOver', { allocated: amount(allocated), over: amount(-remainder) })
                : remainder > 0.005
                  ? t('goals.allocation.summaryLeft', { allocated: amount(allocated), left: amount(remainder) })
                  : t('goals.allocation.summaryExact')}
            </Text>
          )}
        </>
      )}
    </section>
  )
}
