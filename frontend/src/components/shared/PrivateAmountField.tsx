import { useLayoutEffect, useRef, useState, type ComponentProps } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Eye, EyeSlash } from '@phosphor-icons/react'
import { NumericField } from '@/components/shared/NumericInput'
import { useMoney } from '@/hooks/use-money'
import { cn } from '@/lib/utils'

type PrivateAmountFieldProps = ComponentProps<typeof NumericField>

/**
 * The amount field of a form, which no formatter reaches: an `<input>` shows its value as it is.
 *
 * With amounts hidden, a figure the member did not type in this opening (a saved amount, an
 * estimate filled in for them) shows the mask, read-only, until the eye beside the field reveals
 * it: the rest of the form can be edited without it, and saving still sends it. A figure the
 * member types while amounts are hidden is never masked: they are reading what they type. Typing
 * with amounts shown does not count, so hiding them later masks the field like any figure on
 * screen. Mounted per opening, so each edit starts masked again.
 *
 * Takes every prop of `NumericField`; `containerClassName` sizes the field and its eye together.
 */
export function PrivateAmountField({
  value,
  onChange,
  isReadOnly,
  width,
  containerClassName,
  ...props
}: PrivateAmountFieldProps) {
  const { t } = useTranslation()
  const money = useMoney()
  const [revealed, setRevealed] = useState(false)
  const [typed, setTyped] = useState(false)
  // Once revealed the eye stays, an emptied field included, so the box does not widen under the
  // member's typing.
  const isPrivate = money.hidden && !typed && (value !== '' || revealed)
  const masked = isPrivate && !revealed

  // The eye stands level with the box, wherever the field puts it: under a label, under a label
  // and its description, beside the label in a horizontal form, or at the top with the label
  // hidden. Measured rather than guessed, and written straight to the style: a state would draw
  // the form twice. Not items-end, which would follow an error shown under the box.
  const rowRef = useRef<HTMLDivElement>(null)
  const eyeRef = useRef<HTMLSpanElement>(null)
  useLayoutEffect(() => {
    if (!isPrivate) return
    const place = () => {
      const input = rowRef.current?.querySelector('input')
      if (!rowRef.current || !input || !eyeRef.current) return
      const top = input.getBoundingClientRect().top - rowRef.current.getBoundingClientRect().top
      eyeRef.current.style.marginTop = `${Math.max(0, top)}px`
    }
    place()
    // A wider window can move the label beside the box, or unwrap the description.
    window.addEventListener('resize', place)
    return () => window.removeEventListener('resize', place)
  })

  // A field that fills its row keeps doing so beside the eye; a field of a set width keeps it.
  const fills = width === undefined || width === '100%'
  return (
    // The eye sits beside the field rather than in an InputGroup, whose label would be read twice.
    <div ref={rowRef} className={cn('flex items-start gap-2', containerClassName)}>
      <div className={cn('min-w-0', fills && 'flex-1')}>
        <NumericField
          {...props}
          width={width}
          value={masked ? money.quantity(value) : value}
          isReadOnly={isReadOnly || masked}
          onChange={(next) => {
            if (money.hidden && !revealed) setTyped(true)
            onChange(next)
          }}
        />
      </div>
      {isPrivate && (
        <span ref={eyeRef} className="flex shrink-0">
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
