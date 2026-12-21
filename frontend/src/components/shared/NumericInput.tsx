import * as React from "react"
import { TextInput, type TextInputProps } from "@astryxdesign/core/TextInput"

import { Input } from "@/components/ui/input"

/**
 * Sanitize a raw keystroke value to a tolerant numeric string: digits, every
 * "." and "," as typed (parseAmount decides which one is the decimal separator,
 * so "12.500,50" keeps its thousands), and an optional leading minus sign.
 * Everything else is dropped.
 */
function sanitizeNumeric(raw: string): string {
  // Strip anything that is not a digit, separator or minus.
  let cleaned = raw.replace(/[^\d.,-]/g, "")
  // Keep only a leading minus (drop any other "-").
  const negative = cleaned.startsWith("-")
  cleaned = cleaned.replace(/-/g, "")
  return (negative ? "-" : "") + cleaned
}

/**
 * Drop-in numeric input that accepts both "." and "," as separators.
 * Renders a `type="text" inputMode="decimal"` field — unlike `type="number"`,
 * this never rejects a comma in FR locales and shows the numeric mobile keypad.
 *
 * Works with controlled-string forms (reading `e.target.value`) and with
 * react-hook-form `register(name, { setValueAs: parseAmount })` (which also
 * reads the sanitized `e.target.value`).
 */
function NumericInput({
  onChange,
  inputMode = "decimal",
  ...props
}: React.ComponentProps<"input">) {
  // `type="text"` is placed AFTER the spread so it always wins, even if a caller
  // accidentally passes `type`. `inputMode` defaults to `"decimal"` and can be
  // overridden (e.g. `"text"` for signed fields on iOS, where the decimal keypad
  // has no minus key).
  return (
    <Input
      {...props}
      type="text"
      inputMode={inputMode}
      onChange={(e) => {
        const sanitized = sanitizeNumeric(e.target.value)
        if (sanitized !== e.target.value) {
          e.target.value = sanitized
        }
        onChange?.(e)
      }}
    />
  )
}

/**
 * The same tolerant number entry as an Astryx field, for the redesigned dialogs: a label, an
 * optional hint and its error under it. The value stays the typed text, parsed by `parseAmount` on
 * save, so "12,5", "12.5" and "1 234,50" all read as the member meant. Astryx's NumberInput was
 * passed over: it shows `String(value)` at rest ("12.5" in French) and writes a small crypto
 * price as "1e-7", which it then cannot read back.
 */
function NumericField({
  onChange,
  inputMode = "decimal",
  ...props
}: Omit<TextInputProps, "onChange" | "type"> & { onChange: (value: string) => void }) {
  return (
    <TextInput
      {...props}
      type="text"
      inputMode={inputMode}
      autoComplete={props.autoComplete ?? "off"}
      onChange={(value) => onChange(sanitizeNumeric(value))}
    />
  )
}

export { NumericInput, NumericField }
