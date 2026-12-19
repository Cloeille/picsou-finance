import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import type { TextInputProps } from '@astryxdesign/core/TextInput'
import { Eye, EyeSlash } from '@phosphor-icons/react'
import { NumericField } from '@/components/shared/NumericInput'
import { useMoney } from '@/hooks/use-money'

interface PrivateAmountFieldProps {
  label: string
  value: string
  onChange: (value: string) => void
  status?: TextInputProps['status']
  /**
   * The field holds a saved amount: while amounts are hidden, it shows the mask until the eye
   * beside it reveals the figure. A new amount, typed by the member, is never masked.
   */
  isSaved: boolean
}

/**
 * The amount of an edit form. With amounts hidden, the saved one stays out of sight, read-only,
 * until the member reveals it: the rest of the form can be edited without it, and saving still
 * sends it. Mounted per opening, so each edit starts masked again.
 */
export function PrivateAmountField({ label, value, onChange, status, isSaved }: PrivateAmountFieldProps) {
  const { t } = useTranslation()
  const money = useMoney()
  const [revealed, setRevealed] = useState(false)
  const isPrivate = isSaved && money.hidden
  const masked = isPrivate && !revealed

  return (
    // The eye sits beside the field rather than in an InputGroup, whose label would be read twice.
    <div className="flex items-start gap-2">
      <div className="min-w-0 flex-1">
        <NumericField
          label={label}
          value={masked ? money.quantity(value) : value}
          isReadOnly={masked}
          onChange={onChange}
          status={status}
        />
      </div>
      {isPrivate && (
        // Lined up with the box under the label: Astryx's label line (1rem) plus the field's gap
        // (0.5rem), measured. Not items-end, which would follow an error shown under the box.
        <span className="mt-6 flex">
          <Button
            label={t(masked ? 'common.showAmount' : 'common.hideAmount')}
            icon={<Icon icon={masked ? Eye : EyeSlash} />}
            isIconOnly
            variant="secondary"
            onClick={() => setRevealed((shown) => !shown)}
          />
        </span>
      )}
    </div>
  )
}
