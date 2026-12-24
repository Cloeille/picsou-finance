import { useMemo, useState, type Dispatch, type SetStateAction } from 'react'
import { useTranslation } from 'react-i18next'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { RadioList, RadioListItem } from '@astryxdesign/core/RadioList'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ISODateString } from '@astryxdesign/core/utils'
import { DateField } from '@/components/shared/DateField'
import { ASSET_GROUP_OF, ASSET_GROUP_ORDER, assetGroupLabelKey } from '@/features/accounts/asset-groups'
import { DialogForm } from '@/components/shared/DialogForm'
import { NumericField } from '@/components/shared/NumericInput'
import { PrivateAmountField } from '@/components/shared/PrivateAmountField'
import { useMoney } from '@/hooks/use-money'
import { parseAmount } from '@/lib/utils'
import { AllocationPicker } from './AllocationPicker'
import { allocatedTotal, hasIncompleteAllocations } from './plan-math'
import type { GoalFormState } from './goal-form-state'
import type { Account, GoalType } from '@/types/api'

const GOAL_TYPES: GoalType[] = ['SAVINGS_TARGET', 'RECURRING_INVESTMENT']
// Wide enough for a seven-figure amount or a date with its calendar button, narrow enough to fit
// a 375 px phone inside the dialog's padding.
const FIELD_WIDTH = 256

function positiveAmount(raw: string): number | null {
  const parsed = parseAmount(raw)
  return Number.isFinite(parsed) && parsed > 0 ? parsed : null
}

/**
 * The goal form, mounted only while its dialog is open, so each opening starts with no error
 * shown. A missing name, amount, date or account says so under its field once Save is pressed,
 * rather than greying the button out with no reason given. Only an over-allocated split says so
 * at once, in red under the split: the member is looking at the total that went past. Save then
 * refuses it like any other error.
 */
export function GoalForm({
  editing,
  form,
  setForm,
  accounts,
  selectedAccountIds,
  onToggleAccount,
  today,
  saving,
  error,
  onSubmit,
  onClose,
}: {
  editing: boolean
  form: GoalFormState
  setForm: Dispatch<SetStateAction<GoalFormState>>
  accounts: Account[] | undefined
  /** The ticked accounts that exist in the loaded list; a stale id from a link is left out. */
  selectedAccountIds: number[]
  onToggleAccount: (id: number) => void
  today: string
  saving: boolean
  error: string | null
  onSubmit: () => void | Promise<unknown>
  onClose: () => void
}) {
  const { t } = useTranslation()
  const money = useMoney()
  const [attempted, setAttempted] = useState(false)
  const recurring = form.type === 'RECURRING_INVESTMENT'
  // Filed as on the Accounts page, each group in its order and by name within it, so an account
  // is found where the member already looks for it.
  const accountGroups = useMemo(
    () =>
      ASSET_GROUP_ORDER.map((group) => ({
        group,
        accounts: (accounts ?? [])
          .filter((account) => ASSET_GROUP_OF[account.type] === group)
          .sort((a, b) => a.name.localeCompare(b.name)),
      })).filter((entry) => entry.accounts.length > 0),
    [accounts],
  )
  const set = <K extends keyof GoalFormState>(key: K, value: GoalFormState[K]) =>
    setForm((current) => ({ ...current, [key]: value }))

  const monthlyAmount = positiveAmount(form.monthlyAmount) ?? 0
  const overAllocated = recurring && allocatedTotal(form.allocations) - monthlyAmount > 0.005
  const incompleteAllocations = recurring && hasIncompleteAllocations(form.allocations)
  const endDateHasPassed = recurring && form.endDate !== '' && form.endDate.slice(0, 7) < today.slice(0, 7)

  const returnValid = form.expectedReturn.trim() === '' || Number.isFinite(parseAmount(form.expectedReturn))
  const errors = {
    name: form.name.trim() === '' ? t('goals.form.nameRequired') : null,
    target: !recurring && positiveAmount(form.targetAmount) == null ? t('goals.form.amountInvalid') : null,
    deadline: !recurring && form.deadline === '' ? t('goals.form.deadlineRequired') : null,
    monthly: recurring && positiveAmount(form.monthlyAmount) == null ? t('goals.form.amountInvalid') : null,
    // Checked as typed, not on save: a stray letter is a mistake to show now.
    expectedReturn: recurring && !returnValid ? t('goals.form.returnInvalid') : null,
    // Ticked positions with no amount: shown under each line by the picker itself.
    allocations: incompleteAllocations ? t('goals.allocation.lineMissing') : null,
    accounts:
      selectedAccountIds.length === 0
        ? t(recurring ? 'goals.form.fundedAccountRequired' : 'goals.form.accountRequired')
        : null,
  }
  const shown = (key: keyof typeof errors) => (key === 'expectedReturn' || attempted ? errors[key] : null)
  const status = (key: keyof typeof errors) => {
    const message = shown(key)
    return message ? { type: 'error' as const, message } : undefined
  }

  function submit() {
    // An over-allocation is said as it is typed, in red under the split; Save stays pressable
    // and simply refuses it, as it refuses a missing field.
    if (overAllocated || Object.values(errors).some(Boolean)) {
      setAttempted(true)
      return
    }
    return onSubmit()
  }

  return (
    <DialogForm
      title={editing ? t('goals.editGoal') : t('goals.addGoal')}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('common.save')}
      submitting={saving}
      error={error}
    >
      {/* The shape is chosen once: a target and a plan keep different figures, so an existing
          goal does not switch. A list rather than two segments: each choice says what it is, and
          neither name has to be cut to fit a phone. */}
      {!editing && (
        <RadioList
          label={t('goals.goalType')}
          value={form.type}
          onChange={(value) => setForm((current) => ({ ...current, type: value as GoalType, accountIds: [], allocations: [] }))}
        >
          {GOAL_TYPES.map((type) => (
            <RadioListItem
              key={type}
              value={type}
              label={t(`goals.types.${type}`)}
              description={t(`goals.form.typeHint.${type}`)}
            />
          ))}
        </RadioList>
      )}

      <TextInput
        label={t('goals.form.name')}
        // An example helps a blank field, not one that already holds the goal's name.
        description={editing ? undefined : t('goals.form.nameHint')}
        value={form.name}
        onChange={(value) => set('name', value)}
        status={status('name')}
        width="100%"
      />

      {!recurring ? (
        <>
          <div className="grid items-start gap-4 sm:grid-cols-2">
            <PrivateAmountField
              label={t('goals.targetAmount')}
              value={form.targetAmount}
              onChange={(value) => set('targetAmount', value)}
              status={status('target')}
              width="100%"
            />
            <DateField
              label={t('goals.deadline')}
              value={(form.deadline || undefined) as ISODateString | undefined}
              onChange={(value) => set('deadline', value ?? '')}
              status={status('deadline')}
              width="100%"
            />
          </div>
          <section className="flex flex-col gap-1" aria-labelledby="goal-accounts-title">
            <Text weight="medium" color="secondary" id="goal-accounts-title">{t('goals.includedAccounts')}</Text>
            <Text type="supporting" color="secondary">{t('goals.form.accountsHint')}</Text>
            {accountGroups.map(({ group, accounts: groupAccounts }, groupIndex) => (
              <div key={group} className="mt-2 flex flex-col">
                <Text type="label" color="secondary" id={`goal-accounts-${group}`}>{t(assetGroupLabelKey(group))}</Text>
                <ul className="flex flex-col divide-y divide-border" aria-labelledby={`goal-accounts-${group}`}>
                  {groupAccounts.map((account, index) => (
                    <li key={account.id} className="flex items-center justify-between gap-3 py-2">
                      <CheckboxInput
                        label={account.name}
                        value={selectedAccountIds.includes(account.id)}
                        onChange={() => onToggleAccount(account.id)}
                        // The first box carries the error, as a single field in error would.
                        aria-invalid={groupIndex === 0 && index === 0 && shown('accounts') ? true : undefined}
                        className="min-w-0"
                      />
                      {/* A balance, not a variation: never coloured, a debt included. */}
                      <Text color="secondary" hasTabularNumbers className="shrink-0">{money.amount(account.currentBalanceEur)}</Text>
                    </li>
                  ))}
                </ul>
              </div>
            ))}
            {shown('accounts') && (
              <Text role="alert" color="inherit" className="text-destructive">{shown('accounts')}</Text>
            )}
          </section>
        </>
      ) : (
        // One column: half these fields carry a hint and half do not, and side by side their boxes
        // would sit at different heights, by a different amount in each language. Each keeps the
        // width of what it holds. The account follows the amount, since the split depends on both;
        // the optional fields come after, the split last, as it is the longest.
        <>
          <PrivateAmountField
            label={t('goals.monthlyAmount')}
            value={form.monthlyAmount}
            onChange={(value) => set('monthlyAmount', value)}
            status={status('monthly')}
            width={FIELD_WIDTH}
          />
          {/* One account per plan: a single choice, so a list to pick from rather than boxes to tick. */}
          <Selector
            label={t('goals.form.fundedAccount')}
            description={t('goals.form.fundedAccountHint')}
            options={accountGroups.map(({ group, accounts: groupAccounts }) => ({
              type: 'section' as const,
              title: t(assetGroupLabelKey(group)),
              options: groupAccounts.map((account) => ({
                value: String(account.id),
                label: account.name,
                description: money.amount(account.currentBalanceEur),
              })),
            }))}
            value={selectedAccountIds[0] != null ? String(selectedAccountIds[0]) : undefined}
            onChange={(value) => {
              const id = Number(value)
              if (value && id !== selectedAccountIds[0]) onToggleAccount(id)
            }}
            status={status('accounts')}
            presentation="adaptive"
            width="100%"
          />
          <DateField
            label={t('goals.startDate')}
            description={t('goals.form.startHint')}
            value={(form.startDate || undefined) as ISODateString | undefined}
            onChange={(value) => set('startDate', value ?? '')}
            width={FIELD_WIDTH}
          />
          <DateField
            label={t('goals.endDate')}
            description={t('goals.form.endHint')}
            value={(form.endDate || undefined) as ISODateString | undefined}
            onChange={(value) => set('endDate', value ?? '')}
            // Allowed, but worth knowing: an ended plan stops counting everywhere.
            status={endDateHasPassed ? { type: 'warning', message: t('goals.endDatePast') } : undefined}
            width={FIELD_WIDTH}
          />
          <NumericField
            label={t('goals.expectedReturn')}
            description={t('goals.form.returnHint')}
            value={form.expectedReturn}
            onChange={(value) => set('expectedReturn', value)}
            status={status('expectedReturn')}
            width={FIELD_WIDTH}
          />
          <AllocationPicker
            accountId={selectedAccountIds[0] ?? null}
            monthlyAmount={monthlyAmount}
            allocations={form.allocations}
            onChange={(allocations) => set('allocations', allocations)}
            showMissing={attempted}
          />
        </>
      )}
    </DialogForm>
  )
}
