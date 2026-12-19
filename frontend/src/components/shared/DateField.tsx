import type { ComponentProps } from 'react'
import { useTranslation } from 'react-i18next'
import { DateInput } from '@astryxdesign/core/DateInput'
import { resolveLocale } from '@/i18n/locales'

/**
 * Astryx's date field with the calendar week of the language Picsou renders. Astryx starts every
 * week on Sunday unless told otherwise, which reads wrong in French, German and Spanish; going
 * through this field keeps a new form from forgetting it. Every other prop passes through, and an
 * explicit `weekStartsOn` still wins.
 */
export function DateField(props: ComponentProps<typeof DateInput>) {
  const { i18n } = useTranslation()
  return <DateInput weekStartsOn={resolveLocale(i18n.language).weekStartsOn} {...props} />
}
