import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Dialog, DialogHeader } from '@astryxdesign/core/Dialog'
import { Layout, LayoutContent, LayoutFooter } from '@astryxdesign/core/Layout'
import { Selector, type SelectorOptionType } from '@astryxdesign/core/Selector'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { useClassifyHolding, useHoldingClassification } from '@/features/analysis/hooks'
import { extractErrorMessage } from '@/lib/errors'
import { translateCountryName } from '@/lib/utils'
import type {
  HoldingClassificationRequest,
  HoldingClassificationView,
  WealthTier,
} from '@/types/api'
import { shownTicker } from '@/lib/line-code'

/**
 * The Morningstar sectors, in the order the breakdown legend uses. These are the same keys the
 * ETF look-through already emits, so a hand-classified share lands in the very same bucket as a
 * fund's slice rather than starting a parallel vocabulary.
 */
const SECTOR_KEYS = [
  'technology',
  'communication_services',
  'consumer_cyclical',
  'consumer_defensive',
  'healthcare',
  'industrials',
  'utilities',
  'basic_materials',
  'energy',
  'financial_services',
  'real_estate',
] as const

/**
 * Where a holding no data source covers can go.
 *
 * <p>Offered apart from the real sectors and regions because it is a different kind of answer:
 * an ELTIF or an unquoted fund is not badly classified, it is outside the listed world
 * altogether. Without these it would sit in the "to classify" list forever, dragging coverage
 * down and implying a lookup that will never succeed.
 */
const UNLISTED_SECTOR = 'private_equity'
const UNLISTED_COUNTRY = 'XU'

/** The countries the breakdown already knows how to name, ISO 3166-1 alpha-2. */
const COUNTRY_KEYS = [
  'US', 'FR', 'DE', 'GB', 'NL', 'CH', 'IE', 'LU', 'BE', 'ES', 'IT', 'SE', 'DK', 'FI', 'NO',
  'CA', 'JP', 'CN', 'HK', 'KR', 'TW', 'IN', 'SG', 'AU', 'BR',
] as const

const TIER_KEYS: WealthTier[] = [
  'SAFETY_NET',
  'REAL_ESTATE',
  'EQUITY',
  'CRYPTO',
  'ALTERNATIVE',
]

/**
 * "Let Picsou decide": the field keeps no override and follows the data sources. A Selector's
 * value cannot be the empty string, so the choice has a value of its own.
 */
const INHERIT = 'inherit'

const fromChoice = (value: string) => (value === INHERIT ? null : value)

/** Cancel and Save side by side from 640 px; stacked at full width below, Save on top. */
const FOOTER_ROW = 'flex flex-col-reverse gap-3 sm:flex-row sm:justify-end [&>*]:w-full sm:[&>*]:w-auto'

/** A field, then what the sources found or why to change it, in small grey text under it. */
function ClassificationField({
  label,
  value,
  options,
  onChange,
  hint,
}: {
  label: string
  value: string
  options: SelectorOptionType[]
  onChange: (value: string) => void
  hint?: string
}) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col gap-1.5">
      <Selector
        label={label}
        width="100%"
        presentation="adaptive"
        hasSearch={options.length > 12}
        searchPlaceholder={t('common.search')}
        emptySearchText={t('common.noResults')}
        options={options}
        value={value}
        onChange={onChange}
      />
      {hint && <Text type="supporting" color="secondary">{hint}</Text>}
    </div>
  )
}

/**
 * The editor body, mounted only once the current classification has loaded and keyed on it, so
 * every field can seed from a lazy `useState` initializer instead of an effect — the shape the
 * React Compiler's `set-state-in-effect` rule requires, and what the sibling modals already do.
 */
function ClassificationForm({
  header,
  current,
  saving,
  error,
  onSubmit,
  onClose,
}: {
  /** The dialog's header: the form draws the whole layout, its footer with it. */
  header: ReactNode
  current: HoldingClassificationView
  saving: boolean
  error: string | null
  onSubmit: (body: HoldingClassificationRequest) => void
  onClose: () => void
}) {
  const { t, i18n } = useTranslation()
  const language = i18n?.resolvedLanguage ?? i18n?.language

  const [sector, setSector] = useState(() => current.sectorKey ?? INHERIT)
  const [country, setCountry] = useState(() => current.countryKey ?? INHERIT)
  const [tier, setTier] = useState<string>(() => current.wealthTier ?? INHERIT)

  function submit() {
    // "Let Picsou decide" means "stop overriding this field": the backend drops the row once all
    // three are null, so clearing a mistake restores the provider's own answer rather than
    // freezing a blank.
    onSubmit({
      sectorKey: fromChoice(sector),
      countryKey: fromChoice(country),
      wealthTier: fromChoice(tier) as WealthTier | null,
    })
  }

  const inherit = { value: INHERIT, label: t('analysis.classification.inherit') }
  // The unlisted choice sits apart from the real sectors and regions, as a different kind of answer.
  const sectorOptions: SelectorOptionType[] = [
    inherit,
    ...SECTOR_KEYS.map((key) => ({ value: key, label: t(`holdings.insight.sectorNames.${key}`, key) })),
    { type: 'divider' },
    { value: UNLISTED_SECTOR, label: t(`holdings.insight.sectorNames.${UNLISTED_SECTOR}`) },
  ]
  const countryOptions: SelectorOptionType[] = [
    inherit,
    ...COUNTRY_KEYS.map((key) => ({ value: key, label: translateCountryName(t, key, language) })),
    { type: 'divider' },
    { value: UNLISTED_COUNTRY, label: t(`holdings.insight.countryNames.${UNLISTED_COUNTRY}`) },
  ]
  const tierOptions: SelectorOptionType[] = [
    inherit,
    ...TIER_KEYS.map((key) => ({ value: key, label: t(`analysis.tiers.${key}`, key) })),
  ]

  const inferredSector = current.inferredSectorKey
  const inferredCountry = current.inferredCountryKey
  // An axis the line's own profile lacks is taken from the instrument whose price it follows,
  // and only that axis names it.
  const inferredHint = (value: string, source: string | null | undefined) =>
    source
      ? t('analysis.classification.inferredFrom', { value, source })
      : t('analysis.classification.inferred', { value })

  return (
    <Layout
      header={header}
      content={
        <LayoutContent>
          <div className="flex flex-col gap-5">
            {error && <Banner status="error" title={error} role="alert" />}
            {/* What the sources found is shown, never pre-selected: adopting a guess by default
                would turn it into a permanent hand-made override that stops tracking them. */}
            <ClassificationField
              label={t('analysis.classification.sector')}
              value={sector}
              options={sectorOptions}
              onChange={setSector}
              hint={inferredSector
                ? inferredHint(t(`holdings.insight.sectorNames.${inferredSector}`, inferredSector), current.inferredSectorFrom)
                : undefined}
            />
            <ClassificationField
              label={t('analysis.classification.country')}
              value={country}
              options={countryOptions}
              onChange={setCountry}
              hint={inferredCountry
                ? inferredHint(translateCountryName(t, inferredCountry, language), current.inferredCountryFrom)
                : undefined}
            />
            <ClassificationField
              label={t('analysis.classification.tier')}
              value={tier}
              options={tierOptions}
              onChange={setTier}
              hint={t('analysis.classification.tierHint')}
            />
          </div>
        </LayoutContent>
      }
      footer={
        <LayoutFooter>
          <div className={FOOTER_ROW}>
            <Button label={t('common.cancel')} variant="secondary" onClick={onClose} className="picsou-touch-hit" />
            <Button label={t('common.save')} variant="primary" onClick={submit} isLoading={saving} className="picsou-touch-hit" />
          </div>
        </LayoutFooter>
      }
    />
  )
}

/**
 * Corrects what the data sources say about a security: its sector, its region and the wealth
 * tier it counts in. An Astryx dialog, so it opens over the position's own details instead of
 * closing them.
 */
export function HoldingClassificationModal({
  open,
  accountId,
  ticker,
  name,
  onClose,
}: {
  open: boolean
  accountId: number | null
  ticker: string | null
  name?: string | null
  onClose: () => void
}) {
  const { t } = useTranslation()
  const current = useHoldingClassification(accountId, ticker, open)
  // Deliberately here and not inside the form.
  //
  // Saving invalidates the whole ['analysis'] namespace, which includes the per-ticker query this
  // modal reads. The refetch returns the values just saved, the form's remount key changes, and
  // React unmounts it — and TanStack Query drops the callbacks passed to mutate() when the
  // component that called it is gone (mutationObserver checks hasListeners()). So `onSuccess:
  // onClose` never fired: the row was written and the dialog just sat there.
  //
  // This component survives that remount, so its observer is still listening when the mutation
  // resolves. The keyed remount stays, because docs/conventions/frontend.md forbids re-seeding
  // form state from an effect.
  const classify = useClassifyHolding()
  const handleClose = () => {
    classify.reset()
    onClose()
  }

  const header = (
    <DialogHeader
      title={t('analysis.classification.title')}
      subtitle={name && name !== ticker ? [name, shownTicker(ticker)].filter(Boolean).join(' · ') : (ticker ?? undefined)}
      onOpenChange={(next) => { if (!next) handleClose() }}
    />
  )

  return (
    <Dialog
      isOpen={open}
      onOpenChange={(next) => { if (!next) handleClose() }}
      width={480}
      padding={6}
      purpose="form"
    >
      {current.isError && !current.data ? (
        <Layout
          header={header}
          content={
            <LayoutContent>
              <Banner status="error" title={extractErrorMessage(current.error, t('common.error'))} role="alert" />
            </LayoutContent>
          }
          footer={
            <LayoutFooter>
              <div className={FOOTER_ROW}>
                <Button label={t('common.close')} variant="secondary" onClick={handleClose} className="picsou-touch-hit" />
                <Button label={t('common.retry')} variant="primary" onClick={() => void current.refetch()} className="picsou-touch-hit" />
              </div>
            </LayoutFooter>
          }
        />
      ) : current.isPending || !current.data || accountId == null || !ticker ? (
        <Layout
          header={header}
          content={
            <LayoutContent>
              <div className="flex flex-col gap-5" aria-busy>
                <Skeleton height={56} />
                <Skeleton height={56} />
                <Skeleton height={56} />
              </div>
            </LayoutContent>
          }
        />
      ) : (
        <ClassificationForm
          // Remounts when the loaded classification changes, so the lazy initializers re-seed.
          key={`${current.data.ticker}-${current.data.sectorKey}-${current.data.countryKey}-${current.data.wealthTier}`}
          header={header}
          current={current.data}
          saving={classify.isPending}
          error={classify.error ? extractErrorMessage(classify.error, t('common.error')) : null}
          onSubmit={(body) =>
            classify.mutate({ accountId, ticker, body }, { onSuccess: handleClose })
          }
          onClose={handleClose}
        />
      )}
    </Dialog>
  )
}
