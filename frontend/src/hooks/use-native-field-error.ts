import { useState, type FormEvent } from 'react'

/**
 * Keeps the browser's own checks on a field (required, minLength, pattern…) but says what they
 * found under the field, in the app's words, instead of in the browser's bubble.
 *
 * Spread `fieldProps` on the field, show `message` as its error status, call `clear` as the member
 * types. `describe` turns the field's validity into the sentence to show. `fieldProps` is loosely
 * typed because Astryx's fields name no native event, yet hand their other props to the <input>.
 */
export function useNativeFieldError(describe: (validity: ValidityState) => string) {
  const [message, setMessage] = useState<string | null>(null)

  function onInvalid(event: FormEvent<HTMLInputElement>) {
    // Cancelled, the browser draws no bubble and moves no focus: the first field in error takes
    // it instead. A fieldset matches :invalid too, so only the controls are asked for.
    event.preventDefault()
    const input = event.currentTarget
    setMessage(describe(input.validity))
    if (input.form?.querySelector('input:invalid, select:invalid, textarea:invalid') === input) input.focus()
  }

  const fieldProps: Record<string, unknown> = { onInvalid }
  return { fieldProps, message, clear: () => setMessage(null) }
}
