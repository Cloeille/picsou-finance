import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { DialogForm } from '@/components/shared/DialogForm'
import { useUpdateRealEstateMetadata } from '@/features/accounts/hooks'
import { formatApiError } from '@/lib/errors'
import { localeFromLanguage } from '@/lib/utils'
import type { RealEstateMetadata } from '@/types/api'
import {
  PropertyAmenityFields,
  PropertyCategoryField,
  PropertyCostFields,
  PropertyDetailFields,
  PropertyFieldGrid,
  PropertyKindField,
  PropertyPlaceFields,
  PropertySection,
  PropertySizeFields,
  PropertyValuationField,
} from './PropertyFields'
import { draftFromMetadata, errorsAfterChange, propertyRequest, validatePropertyDraft, type PropertyDraft, type PropertyDraftErrors } from './property-draft'

interface EditPropertyDialogProps {
  accountId: number
  accountName: string
  /** Absent for a property whose description was never filled in: the dialog then starts it. */
  metadata: RealEstateMetadata | undefined
  open: boolean
  onClose: () => void
}

/** The whole description of a property, in the fields the add dialog asked part of. */
export function EditPropertyDialog({ open, onClose, ...props }: EditPropertyDialogProps) {
  return (
    <Dialog isOpen={open} onOpenChange={(next) => { if (!next) onClose() }} width={640} padding={6} purpose="form">
      {/* Mounted while open, so each opening starts from the saved description. */}
      {open && <EditPropertyForm {...props} onClose={onClose} />}
    </Dialog>
  )
}

function EditPropertyForm({ accountId, accountName, metadata, onClose }: Omit<EditPropertyDialogProps, 'open'>) {
  const { t, i18n } = useTranslation()
  const idPrefix = useId()
  const update = useUpdateRealEstateMetadata()
  const [draft, setDraft] = useState<PropertyDraft>(() =>
    draftFromMetadata(metadata, localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)),
  )
  const [errors, setErrors] = useState<PropertyDraftErrors>({})
  const [error, setError] = useState<string | null>(null)

  function change(patch: Partial<PropertyDraft>) {
    setDraft((prev) => ({ ...prev, ...patch }))
    setErrors((prev) => errorsAfterChange(prev, patch))
  }

  async function submit() {
    const found = validatePropertyDraft(draft, t)
    setErrors(found)
    if (Object.values(found).some(Boolean)) return
    setError(null)
    try {
      await update.mutateAsync({ id: accountId, data: propertyRequest(draft) })
      onClose()
    } catch (err) {
      setError(formatApiError(err, t, 'property.form.saveError'))
    }
  }

  const fields = { draft, onChange: change, errors }
  return (
    <DialogForm
      title={metadata ? t('property.form.editTitle') : t('property.form.createTitle')}
      subtitle={metadata ? accountName : t('property.form.intro')}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('common.save')}
      submitting={update.isPending}
      error={error}
    >
      <PropertySection title={t('property.form.classification')}>
        <PropertyKindField {...fields} idPrefix={idPrefix} />
        <PropertyCategoryField {...fields} />
      </PropertySection>
      <PropertySection title={t('property.form.address')}>
        <PropertyPlaceFields {...fields} geocodedInsee={metadata?.inseeCode} />
      </PropertySection>
      <PropertySection title={t('property.form.characteristics')}>
        <PropertyFieldGrid>
          <PropertySizeFields {...fields} />
          <PropertyDetailFields {...fields} />
        </PropertyFieldGrid>
        <PropertyAmenityFields {...fields} />
      </PropertySection>
      <PropertySection title={t('property.form.acquisition')}>
        <PropertyCostFields {...fields} withRent />
      </PropertySection>
      <PropertySection title={t('property.form.valuationMode')}>
        <PropertyValuationField {...fields} />
      </PropertySection>
    </DialogForm>
  )
}
