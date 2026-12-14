import { useState, type ComponentProps } from 'react'
import { useTranslation } from 'react-i18next'
import { Eye, EyeSlash } from '@phosphor-icons/react'
import { useController, type Control, type FieldPath, type FieldValues } from 'react-hook-form'
import { NumericInput } from '@/components/shared/NumericInput'
import { AMOUNT_MASK } from '@/lib/money'
import { cn, toOptionalNumber } from '@/lib/utils'
import { useAppStore } from '@/stores/app-store'

type PrivateAmountInputProps = Omit<ComponentProps<typeof NumericInput>, 'value'> & {
  value: string
  /** A static unit at the end of the field ("€"), kept clear of the eye button. */
  unit?: string
}

const PASSIVE_KEYS = new Set(['Tab', 'Escape', 'Enter', 'Shift', 'Control', 'Alt', 'Meta'])

/**
 * A `NumericInput` for an amount that privacy mode hides: an edit form opened during a demo
 * prefills the stored figure, which would otherwise be the one amount left on screen.
 *
 * Masked, the field shows the same fixed-length {@link AMOUNT_MASK} as every displayed amount. The
 * mask replaces the input's value instead of hiding it with CSS: a blur or transparent text
 * leaves the real digits in the DOM and in a copy-paste. Only what is displayed changes. The
 * caller's state keeps the real text, so a save that leaves the field untouched submits the
 * stored amount, and `onChange` is withheld while the mask shows so the mask cannot reach that
 * state.
 *
 * The member reveals the figure by clicking, tapping, tabbing or typing into the field, because
 * nobody can edit a number they cannot read. Focus alone does not count: a dialog focuses its
 * first field when it opens (Radix `FocusScope`), so the envelope or month-end form would open
 * with its figure on screen. Blur masks it again. The eye button keeps it revealed: that is the
 * only way to read a disabled field, and the way to compare two fields side by side.
 *
 * The wrapper is rendered in both modes so that flipping privacy mode never remounts the input.
 */
export function PrivateAmountInput({
  value,
  unit,
  onChange,
  onBlur,
  onPointerDown,
  onKeyDown,
  onKeyUp,
  className,
  ...props
}: PrivateAmountInputProps) {
  const { t } = useTranslation()
  const hidden = useAppStore((s) => s.hideAmounts)
  // The member is working in the field: set by their own gesture, cleared on blur.
  const [active, setActive] = useState(false)
  const [pinned, setPinned] = useState(false)
  const hasValue = value !== ''
  const masked = hidden && hasValue && !active && !pinned
  // Room for whatever sits at the end of the field, set by privacy mode alone so the text does
  // not move when the eye button comes and goes with the value.
  const padding = unit ? (hidden ? 'pr-16' : 'pr-8') : hidden ? 'pr-11' : undefined

  return (
    <div className="relative">
      <NumericInput
        {...props}
        value={masked ? AMOUNT_MASK : value}
        onChange={masked ? undefined : onChange}
        onPointerDown={(e) => {
          setActive(true)
          onPointerDown?.(e)
        }}
        onKeyDown={(e) => {
          // A key that edits reveals the figure before it lands (the update is flushed before the
          // browser inserts the character). Keys that leave, close or submit the form do not.
          if (!PASSIVE_KEYS.has(e.key)) setActive(true)
          onKeyDown?.(e)
        }}
        onKeyUp={(e) => {
          // Tabbing in: the Tab keydown fired on the previous field, its keyup fires here.
          if (e.key === 'Tab') setActive(true)
          onKeyUp?.(e)
        }}
        onBlur={(e) => {
          setActive(false)
          onBlur?.(e)
        }}
        className={cn(padding, className)}
      />
      {unit && (
        <span
          className={cn(
            'pointer-events-none absolute top-1/2 -translate-y-1/2 text-sm text-muted-foreground',
            hidden ? 'right-11' : 'right-3',
          )}
        >
          {unit}
        </span>
      )}
      {hidden && hasValue && (
        <button
          type="button"
          // Keeps the focus in the field when it already has it: no blur, so no one-frame mask.
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => setPinned((p) => !p)}
          className="absolute right-1 top-1/2 inline-flex size-8 -translate-y-1/2 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
          aria-label={pinned ? t('common.hideAmount') : t('common.showAmount')}
          aria-pressed={pinned}
        >
          {pinned ? <EyeSlash className="size-4" /> : <Eye className="size-4" />}
        </button>
      )}
    </div>
  )
}

type PrivateAmountFieldProps<T extends FieldValues> = Omit<
  PrivateAmountInputProps,
  'value' | 'onChange' | 'onBlur' | 'name' | 'ref'
> & {
  control: Control<T>
  name: FieldPath<T>
}

const amountText = (value: unknown) => (value == null ? '' : String(value))

/**
 * {@link PrivateAmountInput} bound to a react-hook-form field holding an optional number.
 *
 * `register` cannot drive it: an uncontrolled input is its own value, so writing the mask into
 * it would write the mask into the form. The form keeps the parsed number and the field keeps the
 * text being typed, which must survive keystrokes that parse to the same number ("12," is 12).
 */
export function PrivateAmountField<T extends FieldValues>({ control, name, ...props }: PrivateAmountFieldProps<T>) {
  // Destructured: the React Compiler treats every read on an object that carries `ref` as a ref
  // read during render.
  const {
    field: { ref, name: fieldName, value, onBlur, onChange },
  } = useController({ control, name })
  const [draft, setDraft] = useState(() => amountText(value))
  // The form can change the value without this field (`setValue`, `reset`). The draft is stale
  // exactly when it no longer parses to what the form holds; `Object.is` treats NaN as itself.
  const text = Object.is(toOptionalNumber(draft), value) ? draft : amountText(value)

  return (
    <PrivateAmountInput
      {...props}
      ref={ref}
      name={fieldName}
      value={text}
      onBlur={onBlur}
      onChange={(e) => {
        setDraft(e.target.value)
        onChange(toOptionalNumber(e.target.value))
      }}
    />
  )
}
