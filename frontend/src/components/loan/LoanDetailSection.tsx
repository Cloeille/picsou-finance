import { Card, CardContent } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { useLoanSummary } from '@/features/accounts/hooks'
import { LoanMonthlyBreakdownCard } from './LoanMonthlyBreakdownCard'
import { LoanProgressCard } from './LoanProgressCard'
import { LoanCostSummaryTable } from './LoanCostSummaryTable'
import { LoanAmortizationChart } from './LoanAmortizationChart'

interface LoanDetailSectionProps {
  accountId: number
}

export function LoanDetailSection({ accountId }: LoanDetailSectionProps) {
  const { data, isLoading, isError } = useLoanSummary(accountId)

  if (isLoading) {
    return (
      <Card>
        <CardContent>
          <Skeleton className="h-32 w-full" />
        </CardContent>
      </Card>
    )
  }

  if (isError || !data) return null

  const { summary, schedule } = data

  return (
    // The cards read the section's width, not the screen's: from 768px the sidebar takes 300px,
    // and two columns at `md:` left the monthly split and the progress figures about 180px.
    <div className="@container space-y-4">
      <div className="grid grid-cols-1 gap-4 @[48rem]:grid-cols-2">
        <LoanMonthlyBreakdownCard summary={summary} />
        <LoanProgressCard summary={summary} />
      </div>
      <LoanCostSummaryTable summary={summary} />
      <LoanAmortizationChart schedule={schedule} />
    </div>
  )
}
