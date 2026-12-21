import { memo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Selector, type SelectorOptionType } from '@astryxdesign/core/Selector'
import { CaretDown } from '@phosphor-icons/react'

/**
 * An operation's category, chosen in place: in a cell of the Operations table (`cell`, a ghost
 * control lined up with the column header) or on a row of the operations to classify (`field`, a
 * bordered field, since choosing is what that row is for).
 *
 * The Astryx Selector keeps its whole list of options in the page even closed, which for a year of
 * operations is some 2,400 options and a second to draw. So until it is pressed the picker is a
 * light button drawn like the Selector's own trigger, and the Selector mounts, open with its search
 * focused, on the first press (or arrow key).
 */
export const CategoryPicker = memo(function CategoryPicker({
  label,
  value,
  shown,
  isEmpty,
  options,
  onChange,
  appearance,
}: {
  /** Names the control for assistive technology; the visible text is `shown`. */
  label: string
  /** The selected option, or none: an archived category is not offered, and `shown` names it. */
  value: string | undefined
  /** What the control reads: the category's name, or the placeholder. */
  shown: string
  /** The operation has no category: `shown` is the placeholder and reads as one. */
  isEmpty: boolean
  options: SelectorOptionType[]
  onChange: (id: string) => void
  appearance: 'cell' | 'field'
}) {
  const { t } = useTranslation()
  const [live, setLive] = useState(false)
  const cell = appearance === 'cell'

  if (live) {
    return (
      <div className={cell ? '-ms-3 w-[calc(100%+0.75rem)] min-w-0' : 'min-w-0'}>
        <Selector
          label={label}
          isLabelHidden
          variant={cell ? 'ghost' : 'input'}
          size={cell ? 'sm' : 'md'}
          width="100%"
          hasSearch
          searchPlaceholder={t('common.search')}
          emptySearchText={t('common.noResults')}
          presentation="adaptive"
          isDefaultOpen
          options={options}
          value={options.length > 0 ? value : undefined}
          placeholder={shown}
          onChange={onChange}
        />
      </div>
    )
  }

  // The same box, padding, type and caret as the Selector's ghost (sm) and input (md) triggers, so
  // nothing moves when it mounts. The cell shifts left by its padding to line up with the header.
  // The text follows the Selector's own label size, which the theme raises under a touch pointer.
  return (
    <div className={cell ? '-ms-3 w-[calc(100%+0.75rem)] min-w-0' : 'min-w-0'}>
      <button
        type="button"
        aria-haspopup="listbox"
        aria-expanded={false}
        onClick={() => setLive(true)}
        onKeyDown={(event) => {
          // The Selector opens on the arrows as well as on Enter and Space.
          if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
            event.preventDefault()
            setLive(true)
          }
        }}
        className={cell
          ? 'flex h-7 w-full cursor-pointer items-center justify-between gap-2 rounded-[10px] px-3 text-start text-[length:var(--text-label-size)] leading-5 font-medium hover:bg-[var(--color-overlay-hover)]'
          : 'flex h-8 w-full cursor-pointer items-center justify-between gap-2 rounded-[10px] border border-[var(--color-border-control)] bg-[var(--color-background-surface)] px-3 text-start text-[length:var(--text-label-size)] leading-5 hover:shadow-[inset_0_0_0_2px_color-mix(in_srgb,var(--color-border-control)_30%,transparent)]'}
      >
        <span className="sr-only">{label}, </span>
        <span className={isEmpty ? 'min-w-0 truncate text-[var(--color-text-secondary)]' : 'min-w-0 truncate'}>{shown}</span>
        <CaretDown aria-hidden className="size-4 shrink-0 text-[var(--color-icon-secondary)]" />
      </button>
    </div>
  )
})
