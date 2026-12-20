import { use, useLayoutEffect, useRef, useState, type ComponentProps } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { FormLayoutContext } from '@astryxdesign/core/FormLayout'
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
    const row = rowRef.current
    if (!isPrivate || !row) return
    const place = () => {
      // The box is Astryx's bordered wrapper, 6 px taller than the bare <input> on each side.
      const input = row.querySelector('input')
      const box = input?.closest('.astryx-text-input') ?? input
      if (!box || !eyeRef.current) return
      // A dialog opening scales its content: the rectangles are scaled, the margin is not, and
      // no resize follows the end of the animation. Measured in layout pixels instead.
      const rowBox = row.getBoundingClientRect()
      const scale = row.offsetHeight > 0 && rowBox.height > 0 ? rowBox.height / row.offsetHeight : 1
      const top = (box.getBoundingClientRect().top - rowBox.top) / scale
      eyeRef.current.style.marginTop = `${Math.max(0, top)}px`
    }
    place()
    // The label's font arriving late, a description unwrapping on a wider window, the label
    // moving beside the box: each resizes the row, so the row is what is watched.
    if (typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(place)
    observer.observe(row)
    return () => observer.disconnect()
  }, [isPrivate])

  // A field that fills its row keeps doing so beside the eye; a field of a set width keeps it.
  const fills = width === undefined || width === '100%'
  // In a form that sets labels beside their boxes, Astryx's Field dissolves into the form's
  // `auto 1fr` grid (label, then box). The row becomes a subgrid of those two columns, so the
  // label stays in line with the others and the eye joins the box in the second column, which
  // gives it room on its right. Up to 480 px the form stacks its fields, and so does the row.
  const besideLabel = use(FormLayoutContext).direction === 'horizontal-labels'
  const layout = !isPrivate
    ? // No eye: nothing wraps the field as far as layout goes, so it sits in any form as a bare
      // NumericField would. The wrapper stays mounted, so masking never remounts the input.
      { row: 'contents', field: 'contents', eye: '' }
    : besideLabel
      ? {
          // The box is placed as explicitly as the eye: grid places explicit items first, and an
          // auto-placed box would find the eye's cell taken and drop to the next line.
          row: 'col-span-full grid grid-cols-subgrid items-start [&_.astryx-field>:last-child]:col-start-2 [&_.astryx-field>:last-child]:row-start-1 [&_.astryx-field>:last-child]:mr-10 max-[480px]:flex max-[480px]:gap-2 max-[480px]:[&_.astryx-field>:last-child]:mr-0',
          // Stacked, the form keeps its own gap between a label and its box: --spacing-4.
          field: 'contents max-[480px]:flex max-[480px]:min-w-0 max-[480px]:flex-1 max-[480px]:flex-col max-[480px]:gap-4',
          eye: 'col-start-2 row-start-1 justify-self-end',
        }
      : { row: 'flex items-start gap-2', field: cn('min-w-0', fills && 'flex-1'), eye: '' }
  return (
    // The eye sits beside the field rather than in an InputGroup, whose label would be read twice.
    <div ref={rowRef} className={cn(layout.row, isPrivate && containerClassName)}>
      <div className={layout.field}>
        <NumericField
          {...props}
          width={width}
          containerClassName={isPrivate ? undefined : containerClassName}
          value={masked ? money.quantity(value) : value}
          isReadOnly={isReadOnly || masked}
          onChange={(next) => {
            if (money.hidden && !revealed) setTyped(true)
            onChange(next)
          }}
        />
      </div>
      {isPrivate && (
        <span ref={eyeRef} className={cn('flex shrink-0', layout.eye)}>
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
