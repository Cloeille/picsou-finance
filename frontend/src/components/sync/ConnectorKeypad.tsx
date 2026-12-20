import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { FieldStatus } from '@astryxdesign/core/FieldStatus'
import { Heading } from '@astryxdesign/core/Heading'
import { Text } from '@astryxdesign/core/Text'
import { formatCountdown } from '@/features/sync/sidecar-errors'

interface ConnectorKeypadProps {
  /** Prefix of the test ids, kept from the pop-up this replaces: `bnp` gives `bnp-keypad-grid`. */
  testIdPrefix: string
  title: string
  description: string
  columns: number
  /** What each key shows, in the bank's shuffled order: a digit, or the bank's own image. */
  keys: ReactNode[]
  /** Each key's name: a rank ("Key 3") where the face is a secret, the digit where it is not. */
  keyLabel: (index: number) => string
  enteredCount: number
  enteredLabel: string
  countdownLabel: string
  secondsLeft: number
  canValidate: boolean
  onPress: (index: number) => void
  onClear: () => void
  onCancel: () => void
  onValidate: () => void
  labels: { cancel: string; clear: string; validate: string }
}

/**
 * A bank's virtual keypad, drawn where the sign-in form was rather than in a pop-up: inside the
 * "Add account" dialog a second dialog on top of it only stacked one more frame. The member clicks
 * the keys showing their own digits; only the clicked positions leave the panel that owns it.
 *
 * As the pop-up did, it takes the focus when it appears and Escape cancels it, without closing a
 * dialog around it.
 */
export function ConnectorKeypad({
  testIdPrefix, title, description, columns, keys, keyLabel, enteredCount, enteredLabel, countdownLabel,
  secondsLeft, canValidate, onPress, onClear, onCancel, onValidate, labels,
}: ConnectorKeypadProps) {
  const { t } = useTranslation()
  const titleId = useId()
  const titleRef = useRef<HTMLHeadingElement>(null)
  // Validate is never greyed out: pressed too early, it says that digits are missing and
  // the message goes as soon as the last one is in.
  const [attempted, setAttempted] = useState(false)

  useEffect(() => {
    titleRef.current?.focus()
    // The panel around the keypad stays when it goes, the keys and the focus on them do not.
    // Once gone, a focus left on nothing goes to what replaced it: the identifier field after
    // a cancel, the code field after the bank asks for one.
    const panel = titleRef.current?.closest('section')?.parentElement
    return () => {
      requestAnimationFrame(() => {
        if (!panel?.isConnected || panel.ownerDocument.activeElement !== panel.ownerDocument.body) return
        const next = panel.querySelector<HTMLElement>('input:not([readonly]):not([type="hidden"])')
          ?? panel.querySelector<HTMLElement>('button:not([aria-disabled="true"])')
        next?.focus()
      })
    }
  }, [])

  return (
    <section
      aria-labelledby={titleId}
      className="flex flex-col gap-4"
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return
        // Cancelled here, the key no longer asks the dialog around the panel to close.
        event.preventDefault()
        event.stopPropagation()
        onCancel()
      }}
    >
      <div className="flex flex-col gap-1">
        <Heading ref={titleRef} id={titleId} level={3} tabIndex={-1}>
          {title}
        </Heading>
        <Text type="supporting" color="secondary">{description}</Text>
      </div>

      {/* Capped so a key stays a finger's width, not a tile across the whole dialog. */}
      <div className="flex w-full max-w-[22rem] flex-col gap-3">
        <div
          data-testid={`${testIdPrefix}-keypad-grid`}
          className="grid gap-2"
          style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}
        >
          {keys.map((face, index) => (
            <button
              key={index}
              type="button"
              aria-label={keyLabel(index)}
              className="flex aspect-square items-center justify-center rounded-lg border border-border bg-background p-1 text-xl font-semibold tabular-nums transition-colors hover:bg-muted active:bg-muted"
              onClick={() => onPress(index)}
            >
              {face}
            </button>
          ))}
        </div>
        <div className="flex items-center justify-between gap-3">
          <div
            data-testid={`${testIdPrefix}-keypad-dots`}
            role="img"
            aria-label={enteredLabel}
            className="flex min-h-4 flex-wrap items-center gap-1.5"
          >
            {Array.from({ length: enteredCount }, (_, index) => (
              <span key={index} data-dot className="size-2.5 rounded-full bg-foreground" />
            ))}
          </div>
          <Text type="supporting" color="secondary">
            {countdownLabel}{' '}
            <span data-testid={`${testIdPrefix}-keypad-countdown`} className="font-medium tabular-nums">
              {formatCountdown(secondsLeft)}
            </span>
          </Text>
        </div>
      </div>

      {attempted && !canValidate && (
        <FieldStatus type="error" variant="detached" message={t('sync.keypad.incomplete')} />
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          type="button"
          label={labels.validate}
          variant="primary"
          onClick={() => (canValidate ? onValidate() : setAttempted(true))}
        />
        <Button type="button" label={labels.clear} variant="secondary" isDisabled={enteredCount === 0} onClick={onClear} />
        <Button type="button" label={labels.cancel} variant="ghost" onClick={onCancel} />
      </div>
    </section>
  )
}
