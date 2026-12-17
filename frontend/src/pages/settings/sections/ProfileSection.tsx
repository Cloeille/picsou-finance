import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Selector } from '@astryxdesign/core/Selector'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import type { ISODateString } from '@astryxdesign/core/utils'
import { useMemberProfile, useSaveMemberProfile } from '@/features/profile/hooks'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { DateField } from '@/components/shared/DateField'
import { ErrorState } from '@/components/shared/ErrorState'
import { NumericField } from '@/components/shared/NumericInput'
import { extractErrorMessage } from '@/lib/errors'
import { getLocale, parseAmount } from '@/lib/utils'
import type {
  HouseholdStatus,
  MemberProfile,
  MemberProfileRequest,
  RiskProfile,
} from '@/types/api'

const HOUSEHOLD_STATUSES: HouseholdStatus[] = ['SINGLE', 'COUPLE']
const RISK_PROFILES: RiskProfile[] = ['PRUDENT', 'BALANCED', 'DYNAMIC', 'AGGRESSIVE']

function numberOrNull(raw: string): number | null {
  if (raw.trim() === '') return null
  const parsed = parseAmount(raw)
  return Number.isFinite(parsed) ? parsed : null
}

/** A stored number in the member's notation ("2,5" in French), ungrouped so it parses back whole. */
function text(value: number | null): string {
  return value == null
    ? ''
    : new Intl.NumberFormat(getLocale(), { useGrouping: false, maximumFractionDigits: 20 }).format(value)
}

/** What the profile holds, in the shape the form saves: the yardstick for "anything changed?". */
function requestOf(profile: MemberProfile): MemberProfileRequest {
  return {
    birthDate: profile.birthDate,
    marginalTaxRate: profile.marginalTaxRate,
    householdStatus: profile.householdStatus,
    taxHouseholdParts: profile.taxHouseholdParts,
    dependents: profile.dependents,
    annualGrossIncome: profile.annualGrossIncome,
    monthlyNetBeforeTax: profile.monthlyNetBeforeTax,
    withholdingTaxRate: profile.withholdingTaxRate,
    monthlySavingsCapacity: profile.monthlySavingsCapacity,
    targetRetirementAge: profile.targetRetirementAge,
    riskProfile: profile.riskProfile,
  }
}

function sameRequest(a: MemberProfileRequest, b: MemberProfileRequest): boolean {
  return (Object.keys(a) as (keyof MemberProfileRequest)[]).every((key) => a[key] === b[key])
}

/** One theme of the situation: its title over fields two to a row once the card has the room. */
function ProfileGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-4 border-t border-border pt-5 first:border-t-0 first:pt-0">
      <Text as="h3" type="label" weight="semibold">
        {title}
      </Text>
      {children}
    </section>
  )
}

// Fields two to a row once the card has the room, each row's fields level at the top.
const FIELDS = 'grid items-start gap-4 @[34rem]:grid-cols-2'

function ProfileForm({
  profile,
  saving,
  saveError,
  onSubmit,
}: {
  profile: MemberProfile
  saving: boolean
  saveError: string | null
  onSubmit: (body: MemberProfileRequest) => void
}) {
  const { t } = useTranslation()

  const [birthDate, setBirthDate] = useState(() => profile.birthDate ?? '')
  const [marginalTaxRate, setMarginalTaxRate] = useState(() => text(profile.marginalTaxRate))
  const [householdStatus, setHouseholdStatus] = useState<HouseholdStatus | null>(
    () => profile.householdStatus,
  )
  const [parts, setParts] = useState(() => text(profile.taxHouseholdParts))
  const [dependents, setDependents] = useState(() => text(profile.dependents))
  const [annualGrossIncome, setAnnualGrossIncome] = useState(() => text(profile.annualGrossIncome))
  const [netBeforeTax, setNetBeforeTax] = useState(() => text(profile.monthlyNetBeforeTax))
  const [withholding, setWithholding] = useState(() => text(profile.withholdingTaxRate))
  const [savingsCapacity, setSavingsCapacity] = useState(
    () => text(profile.monthlySavingsCapacity),
  )
  const [retirementAge, setRetirementAge] = useState(() => text(profile.targetRetirementAge))
  const [riskProfile, setRiskProfile] = useState<RiskProfile | null>(() => profile.riskProfile)

  const body: MemberProfileRequest = {
    birthDate: birthDate === '' ? null : birthDate,
    marginalTaxRate: numberOrNull(marginalTaxRate),
    householdStatus,
    taxHouseholdParts: numberOrNull(parts),
    dependents: numberOrNull(dependents),
    annualGrossIncome: numberOrNull(annualGrossIncome),
    monthlyNetBeforeTax: numberOrNull(netBeforeTax),
    withholdingTaxRate: numberOrNull(withholding),
    monthlySavingsCapacity: numberOrNull(savingsCapacity),
    targetRetirementAge: numberOrNull(retirementAge),
    riskProfile,
  }
  // Compared as parsed values, so "2,50" for a stored 2.5 is no change: the button wakes only for
  // something the server would store differently.
  const changed = !sameRequest(body, requestOf(profile))

  const unset = t('settings.profile.unset')

  return (
    <form
      className="@container flex flex-col gap-5"
      noValidate
      onSubmit={(event) => {
        event.preventDefault()
        if (changed) onSubmit(body)
      }}
    >
      <ProfileGroup title={t('settings.profile.groups.personal')}>
        <div className={FIELDS}>
          {/* The age goes under the field, not between label and field: the row's two fields
              then start level, with no hint pushing one of them down. */}
          <div className="flex flex-col gap-1">
            <DateField
              label={t('settings.profile.birthDate')}
              // The state holds the calendar day in the YYYY-MM-DD shape Astryx reads.
              value={(birthDate || undefined) as ISODateString | undefined}
              onChange={(value) => setBirthDate(value ?? '')}
              width="100%"
              hasClear
            />
            {profile.age != null && (
              <Text type="supporting" color="secondary">
                {t('settings.profile.currentAge', { age: profile.age })}
              </Text>
            )}
          </div>
          <Selector
            label={t('settings.profile.householdStatus')}
            placeholder={unset}
            width="100%"
            presentation="adaptive"
            options={HOUSEHOLD_STATUSES.map((status) => ({
              value: status,
              label: t(`settings.profile.household.${status}`),
            }))}
            value={householdStatus}
            onChange={(value) => setHouseholdStatus(value as HouseholdStatus | null)}
            hasClear
          />
          <NumericField
            label={t('settings.profile.taxHouseholdParts')}
            value={parts}
            onChange={setParts}
            width="100%"
          />
          <NumericField
            label={t('settings.profile.dependents')}
            inputMode="numeric"
            placeholder="0"
            value={dependents}
            onChange={setDependents}
            width="100%"
          />
        </div>
      </ProfileGroup>

      <ProfileGroup title={t('settings.profile.groups.taxAndIncome')}>
        <Text type="supporting" color="secondary">
          {t('settings.profile.incomeHint')}
        </Text>
        <div className={FIELDS}>
          <NumericField
            label={t('settings.profile.annualGrossIncome')}
            value={annualGrossIncome}
            onChange={setAnnualGrossIncome}
            width="100%"
          />
          <NumericField
            label={t('settings.profile.marginalTaxRate')}
            value={marginalTaxRate}
            onChange={setMarginalTaxRate}
            width="100%"
          />
        </div>
        {/* What reaches the account each month, the one income the goals' savings rate reads. */}
        <div className="flex flex-col gap-1">
          <Text type="label" weight="medium">
            {t('settings.profile.netPay')}
          </Text>
          <Text type="supporting" color="secondary">
            {t('settings.profile.netPayHint')}
          </Text>
        </div>
        <div className={FIELDS}>
          <NumericField
            label={t('settings.profile.monthlyNetBeforeTax')}
            value={netBeforeTax}
            onChange={setNetBeforeTax}
            width="100%"
          />
          <NumericField
            label={t('settings.profile.withholdingTaxRate')}
            value={withholding}
            onChange={setWithholding}
            width="100%"
          />
        </div>
        {profile.monthlyNetIncome != null && (
          // Worked out by the server from the saved figures, so it follows a save, not the typing.
          <div className="flex items-baseline justify-between gap-4 rounded-lg bg-muted/60 px-4 py-3">
            <Text type="supporting" color="secondary">
              {t('settings.profile.netIncomeDerived')}
            </Text>
            <CurrencyDisplay value={profile.monthlyNetIncome} className="font-semibold tabular-nums text-foreground" />
          </div>
        )}
      </ProfileGroup>

      <ProfileGroup title={t('settings.profile.groups.investing')}>
        <div className={FIELDS}>
          <NumericField
            label={t('settings.profile.savingsCapacity')}
            value={savingsCapacity}
            onChange={setSavingsCapacity}
            width="100%"
          />
          <NumericField
            label={t('settings.profile.retirementAge')}
            inputMode="numeric"
            value={retirementAge}
            onChange={setRetirementAge}
            width="100%"
          />
          <Selector
            label={t('settings.profile.riskProfile')}
            placeholder={unset}
            width="100%"
            presentation="adaptive"
            options={RISK_PROFILES.map((risk) => ({ value: risk, label: t(`settings.profile.risk.${risk}`) }))}
            value={riskProfile}
            onChange={(value) => setRiskProfile(value as RiskProfile | null)}
            hasClear
          />
        </div>
      </ProfileGroup>

      {saveError && <Banner status="error" title={t('common.error')} description={saveError} role="alert" />}

      <div className="flex justify-end border-t border-border pt-4">
        <Button type="submit" variant="primary" label={t('common.save')} isLoading={saving} isDisabled={!changed} />
      </div>
    </form>
  )
}

/**
 * Settings → Profile, "Your situation": the facts the projections and the goals' savings rate read,
 * every one optional. One save for the whole form, awake only once something differs.
 */
export function ProfileSection() {
  const { t } = useTranslation()
  const { data: profile, isLoading, isError, refetch } = useMemberProfile()
  const save = useSaveMemberProfile()

  if (isError) {
    return <ErrorState title={t('common.error')} onRetry={() => void refetch()} />
  }

  if (isLoading || !profile) return <Skeleton height={256} width="100%" />

  return (
    <ProfileForm
      // A saved profile comes back with its derived figures: the form starts again from it.
      key={JSON.stringify(profile)}
      profile={profile}
      saving={save.isPending}
      saveError={save.error ? extractErrorMessage(save.error) : null}
      onSubmit={(body) => save.mutate(body, { onSuccess: () => toast.success(t('settings.profile.saved')) })}
    />
  )
}
