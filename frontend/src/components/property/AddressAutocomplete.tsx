import { useId, useState, type KeyboardEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { MapPin } from '@phosphor-icons/react'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { useAddressSearch } from '@/features/geocoding/hooks'
import { cn } from '@/lib/utils'
import type { GeocodeSuggestion } from '@/types/api'

interface AddressAutocompleteProps {
  label: string
  description?: string
  value: string
  onChange: (value: string) => void
  /** Fired when a suggestion is picked, so the caller can fill postcode and city too. */
  onSelect: (suggestion: GeocodeSuggestion) => void
  placeholder?: string
  status?: { type: 'error'; message: string }
  isOptional?: boolean
}

/**
 * Address field with suggestions from the Base Adresse Nationale.
 *
 * <p>Free text first: an address the national base does not know is still an address, so the
 * typed text is the value and a suggestion only fills it in, with its postcode and town. That is
 * why this is not Astryx's Typeahead, whose value is one of its items.
 *
 * <p>Deliberately not a map. The resolved address label already tells the member everything they
 * need to confirm, and a cartography dependency would weigh more than the whole form.
 *
 * <p>The suggestions sit in the flow under the field rather than over the fields below: in a
 * dialog that scrolls, a floating list would be cut off by its edge on a phone.
 */
export function AddressAutocomplete({
  label, description, value, onChange, onSelect, placeholder, status, isOptional,
}: AddressAutocompleteProps) {
  const { t } = useTranslation()
  const listId = useId()
  const [open, setOpen] = useState(false)
  const [touched, setTouched] = useState(false)
  // The suggestion the arrow keys are on, -1 while the caret is in the text.
  const [active, setActive] = useState(-1)
  const { data: suggestions = [], isFetching } = useAddressSearch(value, touched)
  const searching = touched && value.trim().length >= 3
  const showList = open && suggestions.length > 0

  const pick = (suggestion: GeocodeSuggestion) => {
    onSelect(suggestion)
    setOpen(false)
    setActive(-1)
  }

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (!showList) return
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      const step = event.key === 'ArrowDown' ? 1 : -1
      // Past either end the caret goes back to the text, as in a browser's own suggestions.
      setActive((current) => {
        const next = current + step
        if (next >= suggestions.length) return -1
        if (next < -1) return suggestions.length - 1
        return next
      })
    } else if (event.key === 'Enter' && active >= 0) {
      // Enter on a suggestion picks it; it must not also submit the dialog's form.
      event.preventDefault()
      pick(suggestions[active])
    } else if (event.key === 'Escape') {
      // Closes the list only: the dialog around it stays open.
      event.preventDefault()
      event.stopPropagation()
      setOpen(false)
      setActive(-1)
    }
  }

  return (
    <div className="flex flex-col gap-1">
      <TextInput
        label={label}
        description={description}
        value={value}
        placeholder={placeholder}
        status={status}
        isOptional={isOptional}
        isLoading={isFetching}
        autoComplete="off"
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={showList}
        aria-controls={showList ? listId : undefined}
        aria-activedescendant={showList && active >= 0 ? `${listId}-${active}` : undefined}
        onChange={(next) => {
          onChange(next)
          setTouched(true)
          setOpen(true)
          setActive(-1)
        }}
        onKeyDown={onKeyDown}
        // Delayed so a click on a suggestion registers before the list unmounts.
        onBlur={() => setTimeout(() => setOpen(false), 150)}
        onFocus={() => value.trim().length >= 3 && setOpen(true)}
      />

      {showList && (
        <ul
          id={listId}
          role="listbox"
          aria-label={label}
          className="flex max-h-60 flex-col overflow-y-auto rounded-[var(--radius-container)] border border-[var(--color-border)] bg-[var(--color-background-surface)] p-1"
        >
          {suggestions.map((suggestion, index) => (
            <li
              key={`${suggestion.label}-${suggestion.inseeCode}`}
              id={`${listId}-${index}`}
              role="option"
              aria-selected={index === active}
              className={cn(
                'flex cursor-pointer items-start gap-2 rounded-[var(--radius-element)] px-3 py-2 text-sm text-[var(--color-text-primary)] hover:bg-[var(--color-background-muted)]',
                index === active && 'bg-[var(--color-background-muted)]',
              )}
              // The press would blur the field first and close the list under the pointer.
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => pick(suggestion)}
            >
              <span className="mt-0.5 shrink-0">
                <Icon icon={MapPin} size="sm" color="secondary" />
              </span>
              <span className="min-w-0">{suggestion.label}</span>
            </li>
          ))}
        </ul>
      )}

      {open && searching && !isFetching && suggestions.length === 0 && (
        <Text type="supporting" color="secondary" role="status">{t('property.address.noMatch')}</Text>
      )}
    </div>
  )
}
