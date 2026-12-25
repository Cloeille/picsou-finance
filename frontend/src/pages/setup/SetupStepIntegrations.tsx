import { useMemo, useState, type ComponentType } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Button } from '@astryxdesign/core/Button'
import { EmptyState } from '@astryxdesign/core/EmptyState'
import { Icon } from '@astryxdesign/core/Icon'
import { Tab, TabList } from '@astryxdesign/core/TabList'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { MagnifyingGlass } from '@phosphor-icons/react'
import { EXCHANGE_KEYWORDS } from '@/features/sync/crypto-names'
import { IntegrationCard } from './components/IntegrationCard'
import { SetupHeader } from './components/SetupHeader'
import {
  BitcoinLogo,
  BnpParibasLogo,
  BourseDirectLogo,
  BoursoBankLogo,
  EnableBankingLogo,
  FinaryLogo,
  FortuneoLogo,
  LaBanquePostaleLogo,
  RevolutLogo,
  TradeRepublicLogo,
} from './components/IntegrationLogos'
import { useSetupFlowStore, type IntegrationKey } from '@/stores/setup-flow-store'

type CategoryKey = 'all' | 'banks' | 'brokerage' | 'wealth'

interface CatalogEntry {
  key: IntegrationKey
  category: Exclude<CategoryKey, 'all'>
  icon: ComponentType<{ className?: string }>
  route: string
  keywords: string
}

/**
 * Ordered catalog — consumed here and later in Settings → Integrations.
 * The order also drives the sub-step navigation: after "Continue" we route
 * to the first *selected* integration in this exact sequence, so the user
 * always gets a predictable path regardless of tick order.
 */
const CATALOG: CatalogEntry[] = [
  {
    key: 'enablebanking',
    category: 'banks',
    icon: EnableBankingLogo,
    route: '/setup/integrations/enablebanking',
    keywords: 'psd2 banque europe open banking',
  },
  {
    key: 'bnp',
    category: 'banks',
    icon: BnpParibasLogo,
    route: '/setup/integrations/bnp',
    keywords: 'bnp paribas hello bank banque pea cto livret assurance vie pret',
  },
  {
    key: 'boursobank',
    category: 'banks',
    icon: BoursoBankLogo,
    route: '/setup/integrations/boursobank',
    keywords: 'boursorama banque pea cto livret',
  },
  {
    key: 'fortuneo',
    category: 'banks',
    icon: FortuneoLogo,
    route: '/setup/integrations/fortuneo',
    keywords: 'banque pea cto compte courant',
  },
  {
    key: 'lbp',
    category: 'banks',
    icon: LaBanquePostaleLogo,
    route: '/setup/integrations/lbp',
    keywords: 'la banque postale livret a lep ldds',
  },
  {
    key: 'revolut',
    category: 'banks',
    icon: RevolutLogo,
    route: '/setup/integrations/revolut',
    keywords: 'neobanque carte pockets vaults',
  },
  {
    key: 'boursedirect',
    category: 'brokerage',
    icon: BourseDirectLogo,
    route: '/setup/integrations/boursedirect',
    keywords: 'courtier bourse pea cto actions etf',
  },
  {
    key: 'traderepublic',
    category: 'brokerage',
    icon: TradeRepublicLogo,
    route: '/setup/integrations/traderepublic',
    keywords: 'courtier bourse etf actions epargne',
  },
  {
    key: 'finary',
    category: 'wealth',
    icon: FinaryLogo,
    route: '/setup/integrations/finary',
    keywords: 'agregateur patrimoine holdings',
  },
  {
    key: 'crypto',
    category: 'wealth',
    icon: BitcoinLogo,
    route: '/setup/integrations/crypto',
    keywords: `${EXCHANGE_KEYWORDS} bitcoin ethereum exchange api`,
  },
]

const CATEGORIES: CategoryKey[] = ['all', 'banks', 'brokerage', 'wealth']
const PANEL_ID = 'setup-integrations-panel'

function normalize(value: string): string {
  return value
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .trim()
}

export function SetupStepIntegrations() {
  const { t } = useTranslation()
  const navigate = useNavigate()

  const selected = useSetupFlowStore((s) => s.selectedIntegrations)
  const toggle = useSetupFlowStore((s) => s.toggleIntegration)

  const [query, setQuery] = useState('')
  const [category, setCategory] = useState<CategoryKey>('all')

  const count = selected.length

  const filteredCatalog = useMemo(() => {
    const q = normalize(query)
    return CATALOG.filter((item) => {
      if (category !== 'all' && item.category !== category) return false
      if (!q) return true
      const haystack = normalize(
        `${t(`setup.integrations.cards.${item.key}.title`)} ${t(`setup.integrations.cards.${item.key}.description`)} ${item.keywords}`
      )
      return haystack.includes(q)
    })
  }, [category, query, t])

  /**
   * Determine which screen to push to next. The `CATALOG` array is the
   * canonical ordering — we find the first selected entry in that order,
   * not in the toggle-click order. If nothing selected, we hop straight
   * to the Done screen with nothing flipped server-side.
   */
  const handleContinue = () => {
    const firstSelected = CATALOG.find((c) => selected.includes(c.key))
    navigate(firstSelected ? firstSelected.route : '/setup/done')
  }

  const hintKey = count === 0 ? 'setup.integrations.hint.none' : 'setup.integrations.hint.some'

  return (
    <div className="flex flex-col gap-6">
      <SetupHeader title={t('setup.integrations.title')}>{t('setup.integrations.subtitle')}</SetupHeader>

      <div className="flex flex-col gap-3">
        <TextInput
          type="search"
          label={t('setup.integrations.searchLabel')}
          isLabelHidden
          placeholder={t('setup.integrations.searchPlaceholder')}
          startIcon={<Icon icon={MagnifyingGlass} />}
          value={query}
          onChange={setQuery}
          hasClear
          width="100%"
        />
        {/* The four kinds as tabs over one list: they scroll sideways when a phone is too
            narrow for them, rather than cutting their names short. */}
        <TabList
          role="tablist"
          aria-label={t('setup.integrations.categoriesLabel')}
          value={category}
          onChange={(value) => setCategory(value as CategoryKey)}
          hasDivider
        >
          {CATEGORIES.map((cat) => (
            <Tab key={cat} value={cat} label={t(`setup.integrations.categories.${cat}`)} panelId={PANEL_ID} />
          ))}
        </TabList>
      </div>

      <div id={PANEL_ID} role="tabpanel" aria-label={t(`setup.integrations.categories.${category}`)}>
        {filteredCatalog.length > 0 ? (
          <ul className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            {filteredCatalog.map(({ key, icon }) => (
              <li key={key} className="min-w-0">
                <IntegrationCard
                  icon={icon}
                  title={t(`setup.integrations.cards.${key}.title`)}
                  description={t(`setup.integrations.cards.${key}.description`)}
                  checked={selected.includes(key)}
                  onToggle={() => toggle(key)}
                />
              </li>
            ))}
          </ul>
        ) : (
          <EmptyState
            isCompact
            title={t('setup.integrations.empty')}
            actions={
              <Button
                label={t('setup.integrations.resetFilter')}
                variant="secondary"
                onClick={() => {
                  setQuery('')
                  setCategory('all')
                }}
              />
            }
          />
        )}
      </div>

      <div className="flex flex-col gap-3">
        <Text color="secondary" className="text-center" aria-live="polite">
          {t(hintKey, { count })}
        </Text>
        <Button
          label={count === 0 ? t('setup.integrations.skipAll') : t('setup.integrations.continue')}
          variant="primary"
          onClick={handleContinue}
          className="w-full"
        />
      </div>
    </div>
  )
}
