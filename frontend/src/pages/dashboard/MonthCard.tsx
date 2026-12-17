import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { formatLocalDate } from '@/lib/utils'
import { useMonthOutlook } from '@/pages/budget/month-outlook'
import { CardTitleRow, CardLink } from '@/components/shared/CardTitleRow'

/**
 * Money in and out of the current budget cycle, and what is left: the question an ordinary
 * member asks most, which the home page did not answer. What is left is the Budget's own amount
 * (savings and the dues ahead taken off), so the two pages never give two figures for it.
 */
export function MonthCard() {
  const { t } = useTranslation()
  const money = useMoney()
  const { data, isError } = useMonthOutlook()
  const whole = (v: number) => money.amount(v, undefined, { maximumFractionDigits: 0 })

  let body
  if (isError && !data) {
    body = <Text color="secondary">{t('dashboard.month.error')}</Text>
  } else if (!data) {
    body = <Skeleton height={96} />
  } else if (data.income === 0 && data.expense === 0) {
    body = <Text color="secondary">{t('dashboard.month.empty')}</Text>
  } else {
    body = (
      <div className="flex flex-col gap-4">
        <div className="grid grid-cols-2 gap-4">
          <div className="flex flex-col gap-0.5">
            <Text type="supporting">{t('dashboard.month.in')}</Text>
            <Text weight="semibold" size="lg" hasTabularNumbers>{whole(data.income)}</Text>
          </div>
          <div className="flex flex-col gap-0.5">
            <Text type="supporting">{t('dashboard.month.out')}</Text>
            <Text weight="semibold" size="lg" hasTabularNumbers>{whole(data.expense)}</Text>
          </div>
        </div>
        <ProgressBar
          label={t('dashboard.month.spentShare')}
          value={data.income > 0 ? Math.min(100, (data.expense / data.income) * 100) : 100}
          // Red only once spending has passed income: an overspend, one of the few cases the palette
          // keeps red for.
          variant={data.income - data.expense < 0 ? 'error' : 'accent'}
          isLabelHidden
        />
        <Text color="secondary">
          {data.leftAtEnd >= 0
            ? t('dashboard.month.left', { amount: whole(data.leftAtEnd), date: formatLocalDate(data.to) })
            : t('dashboard.month.over', { amount: whole(-data.leftAtEnd), date: formatLocalDate(data.to) })}
        </Text>
      </div>
    )
  }

  return (
    <Card padding={5} height="100%">
      <CardTitleRow
        title={t('dashboard.month.title')}
        info={{ label: t('dashboard.month.helpLabel'), content: t('dashboard.month.help') }}
        action={<CardLink label={t('nav.budget')} href="/budget" />}
      />
      {body}
    </Card>
  )
}
