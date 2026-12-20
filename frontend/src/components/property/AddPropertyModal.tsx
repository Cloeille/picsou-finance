import { useId, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Step, Stepper } from '@astryxdesign/core/Stepper'
import { TextInput } from '@astryxdesign/core/TextInput'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useCreateAccount, useRefreshValuation, useUpdateRealEstateMetadata } from '@/features/accounts/hooks'
import { formatApiError } from '@/lib/errors'
import {
  PropertyCategoryField,
  PropertyCostFields,
  PropertyFieldGrid,
  PropertyKindField,
  PropertyPlaceFields,
  PropertySizeFields,
} from './PropertyFields'
import {
  EMPTY_PROPERTY_DRAFT,
  costBasis,
  errorsAfterChange,
  isEstimable,
  propertyRequest,
  validatePropertyDraft,
  type PropertyDraft,
  type PropertyDraftErrors,
} from './property-draft'

interface AddPropertyModalProps {
  open: boolean
  onOpenChange: (open: boolean) => void
}

const NAME_MAX = 100

/** The fields each step checks before moving on; the others wait for their own step. */
const STEP_FIELDS: readonly (readonly (keyof PropertyDraft)[])[] = [
  [],
  ['address', 'postalCode', 'city', 'surfaceArea', 'landArea', 'rooms', 'bedrooms', 'bathrooms', 'floorNumber'],
  ['purchasePrice', 'notaryFees', 'agencyFees', 'worksCost'],
]

type Errors = PropertyDraftErrors & { name?: string }

/**
 * Guided flow for adding a property.
 *
 * <p>Exists because the generic "Manuel" path was the only way in, and nobody looks for their
 * house under "create an account manually". It also does in one pass what that path left the
 * member to discover: create the account, save the description, and run the first estimate.
 *
 * <p>Three steps, ordered so the estimate-critical fields come first: kind, living area and
 * address are what the valuation needs; everything after refines it. The rest of the
 * description waits for the property's page, in the same fields.
 */
export function AddPropertyModal({ open, onOpenChange }: AddPropertyModalProps) {
  return (
    // One height for every step, as the add-account dialog has: a dialog sized to each would move
    // its title and its steps up and down the screen as the member goes through them. The
    // content scrolls between the steps and the buttons when a phone is shorter than that.
    <Dialog
      isOpen={open}
      onOpenChange={onOpenChange}
      width={640}
      padding={6}
      purpose="form"
      className="h-[min(44rem,calc(100dvh-2rem))]"
    >
      {/* Mounted while open: each opening starts from an empty form, not the last attempt. */}
      {open && <AddPropertyForm onClose={() => onOpenChange(false)} />}
    </Dialog>
  )
}

function AddPropertyForm({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const idPrefix = useId()
  const createAccount = useCreateAccount()
  const updateMetadata = useUpdateRealEstateMetadata()
  const refreshValuation = useRefreshValuation()

  const [step, setStep] = useState(0)
  const [name, setName] = useState('')
  const [draft, setDraft] = useState<PropertyDraft>(EMPTY_PROPERTY_DRAFT)
  const [errors, setErrors] = useState<Errors>({})
  const [error, setError] = useState<string | null>(null)
  // Survives a failed save: the account is created before its description is saved, so a retry
  // after the second call failed must reuse it. Without this the member gets a second empty
  // property on every attempt, and no hint the first one exists.
  const [createdAccountId, setCreatedAccountId] = useState<number | null>(null)
  const submitting = createAccount.isPending || updateMetadata.isPending

  function change(patch: Partial<PropertyDraft>) {
    setDraft((prev) => ({ ...prev, ...patch }))
    setErrors((prev) => errorsAfterChange(prev, patch))
  }

  /** What the current step cannot take yet, in words. */
  function stepErrors(): Errors {
    const found: Errors = validatePropertyDraft(draft, t, STEP_FIELDS[step])
    if (step === 0) {
      const trimmed = name.trim()
      if (draft.propertyType === '') found.propertyType = t('property.validation.kindRequired')
      if (trimmed === '') found.name = t('accounts.form.nameRequired')
      else if (trimmed.length > NAME_MAX) found.name = t('accounts.form.nameTooLong')
    }
    return found
  }

  async function save() {
    setError(null)
    try {
      let accountId = createdAccountId
      if (accountId == null) {
        const basis = costBasis(draft)
        const created = await createAccount.mutateAsync({
          name: name.trim(),
          type: 'REAL_ESTATE',
          currency: 'EUR',
          // Seeded from what the property cost, so it never shows 0 € and a 100 % loss while
          // waiting for its first estimate. A successful estimate replaces it at once.
          currentBalance: basis > 0 ? basis : undefined,
          isManual: true,
        })
        accountId = created.id
        setCreatedAccountId(accountId)
      }
      await updateMetadata.mutateAsync({ id: accountId, data: propertyRequest(draft) })
      // Not awaited: the property's page shows the outcome, and a slow or unavailable source must
      // not hold the dialog open.
      if (isEstimable(draft.propertyType)) refreshValuation.mutate(accountId)
      onClose()
      navigate(`/accounts/${accountId}`)
    } catch (err) {
      setError(formatApiError(err, t, 'property.add.error'))
    }
  }

  function onSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (submitting) return
    const found = stepErrors()
    setErrors(found)
    if (Object.values(found).some(Boolean)) {
      // The first field to fix takes the focus, as in any form here. The kind is a group of
      // cards, whose first radio stands for it.
      const form = event.currentTarget
      requestAnimationFrame(() =>
        form.querySelector<HTMLElement>('[aria-invalid="true"], [data-invalid="true"] input')?.focus(),
      )
      return
    }
    if (step < 2) setStep(step + 1)
    else void save()
  }

  return (
    // Enter in a field moves on, as the button does: the form draws no box, so the dialog's
    // header and footer keep their places.
    <form className="contents" noValidate onSubmit={onSubmit}>
      <DialogLayout
        title={t('property.add.title')}
        subtitle={t(`property.add.step${step + 1}Hint`)}
        onClose={onClose}
        step={String(step)}
        error={error}
        footer={
          <DialogActions>
            <Button
              label={step === 0 ? t('common.cancel') : t('common.back')}
              variant="secondary"
              onClick={() => (step === 0 ? onClose() : setStep(step - 1))}
              isDisabled={submitting}
              className="picsou-touch-hit"
            />
            <Button
              type="submit"
              label={step < 2 ? t('common.next') : t('property.add.submit')}
              variant="primary"
              isLoading={submitting}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        {/* gap-2: on a phone the steps fold into bars over the current step's name, which Astryx
            sets flush against them; the gap only exists in that folded layout. */}
        <Stepper activeStep={step} label={t('property.add.progress')} density="compact" className="gap-2">
          <Step step={0} label={t('property.add.steps.kind')} />
          <Step step={1} label={t('property.add.steps.place')} />
          <Step step={2} label={t('property.add.steps.cost')} />
        </Stepper>

        {step === 0 && (
          <>
            <PropertyKindField draft={draft} onChange={change} errors={errors} idPrefix={idPrefix} />
            <PropertyCategoryField draft={draft} onChange={change} errors={errors} />
            <TextInput
              label={t('property.add.name')}
              value={name}
              placeholder={t('property.add.namePlaceholder')}
              onChange={(value) => {
                setName(value)
                setErrors((prev) => ({ ...prev, name: undefined }))
              }}
              status={errors.name ? { type: 'error', message: errors.name } : undefined}
              autoComplete="off"
            />
          </>
        )}
        {step === 1 && (
          <>
            <PropertyPlaceFields draft={draft} onChange={change} errors={errors} />
            <PropertyFieldGrid>
              <PropertySizeFields draft={draft} onChange={change} errors={errors} />
            </PropertyFieldGrid>
          </>
        )}
        {step === 2 && <PropertyCostFields draft={draft} onChange={change} errors={errors} />}
      </DialogLayout>
    </form>
  )
}
