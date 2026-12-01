import { useTranslation } from 'react-i18next'
import { Info } from '@phosphor-icons/react'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { Button } from '@/components/ui/button'
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '@/components/ui/tooltip'
import { FRENCH_HOUSEHOLD_SAVINGS_RATE } from '@/lib/constants'
import { formatPercent } from '@/lib/utils'
import { monthlyContributions } from './plan-math'
import type { GoalProgress } from '@/types/api'

interface SavingsRateSummaryProps {
  /** The member's recurring plans; the card decides for itself which are running. */
  plans: GoalProgress[]
  /**
   * Net monthly income from the settings profile — what actually lands in the account. Null
   * until both figures behind it are stated, which is when the card asks instead of computing.
   */
  monthlyNetIncome: number | null
  /** ISO date, passed in rather than read here so the component stays pure. */
  today: string
  onOpenSettings: () => void
}

/**
 * What share of their income the member is putting aside every month, against the national
 * average.
 *
 * The denominator is **net** income, because that is what INSEE's rate uses too: "revenu
 * disponible brut" is gross of capital consumption, not of tax — it is measured after
 * compulsory levies. Dividing by a gross salary would understate the rate by roughly a quarter
 * and put the two sides of the comparison on different bases.
 *
 * They are still not the same quantity — disposable income is not salary, and standing orders
 * are not all of saving — so the tooltip quotes the definition rather than presenting the
 * comparison as arithmetic. It answers "more or less than people around me", which is the
 * question being asked.
 *
 * One line beside the section heading rather than a card: a card in a list of plans read as one
 * more plan, and this is a total over them, not an item of the list.
 */
export function SavingsRateSummary({
  plans,
  monthlyNetIncome,
  today,
  onOpenSettings,
}: SavingsRateSummaryProps) {
  const { t } = useTranslation()

  const contributions = monthlyContributions(plans, today)
  if (contributions <= 0) return null

  const total = (
    <span>
      <CurrencyDisplay value={contributions} className="font-medium text-foreground" />{' '}
      {t('goals.savingsRate.perMonth')}
    </span>
  )

  // No income stated: show what is being put aside and say what is missing, rather than
  // inventing a denominator. Same principle as the allocation targets form, which never guesses
  // an expense on the member's behalf.
  if (monthlyNetIncome == null || monthlyNetIncome <= 0) {
    return (
      <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-muted-foreground">
        {total}
        <span aria-hidden="true">·</span>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="h-auto px-1.5 py-0.5 text-sm font-medium text-primary hover:text-primary"
          onClick={onOpenSettings}
          title={t('goals.savingsRate.needsIncome')}
        >
          {t('goals.savingsRate.setIncome')}
        </Button>
      </p>
    )
  }

  const rate = (contributions / monthlyNetIncome) * 100

  return (
    <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-muted-foreground">
      {total}
      <span aria-hidden="true">·</span>
      <span className="inline-flex items-center gap-1.5">
        {t('goals.savingsRate.title')}
        {/* A ratio, so it stays legible in privacy mode -- the amounts beside it do not. */}
        <span className="font-semibold tabular-nums text-foreground">{formatPercent(rate)}</span>
        {/* Wrapped locally like AccountCard: providers.tsx already supplies one app-wide,
            but this keeps the line renderable on its own. */}
        <TooltipProvider>
          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                aria-label={t('goals.savingsRate.benchmarkLabel')}
                className="text-muted-foreground hover:text-foreground"
              >
                <Info className="size-3.5" />
              </button>
            </TooltipTrigger>
            <TooltipContent className="max-w-xs">
              {t('goals.savingsRate.benchmark', { rate: formatPercent(FRENCH_HOUSEHOLD_SAVINGS_RATE) })}
            </TooltipContent>
          </Tooltip>
        </TooltipProvider>
      </span>
    </p>
  )
}
