import { useTranslation } from 'react-i18next'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Text } from '@astryxdesign/core/Text'

/** The Flex Query sections, fields and delivery settings the IBKR sync relies on, in Client Portal's order. */
const STEPS = ['open', 'openPositions', 'accountInformation', 'trades', 'cashReport', 'delivery', 'token'] as const

/**
 * How to build the Flex Query, collapsed by default and shown connected or not: the same
 * disclosure as the other "how it works" rows, so it reads as help and not as a step.
 */
export function IbkrFlexGuide() {
  const { t } = useTranslation()
  return (
    <Collapsible trigger={<Text weight="semibold">{t('sync.ibkr.guide.title')}</Text>} defaultIsOpen={false}>
      <ol className="flex list-decimal flex-col gap-2 ps-5 pt-2">
        {STEPS.map((step) => (
          <li key={step}>
            <Text type="supporting" color="secondary">{t(`sync.ibkr.guide.${step}`)}</Text>
          </li>
        ))}
      </ol>
    </Collapsible>
  )
}
