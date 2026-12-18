import { useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Heading } from '@astryxdesign/core/Heading'
import { Layout, LayoutContent, LayoutFooter } from '@astryxdesign/core/Layout'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'

interface ConfirmDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  /**
   * One sentence as a string; several parts (a warning, a summary, a note) as nodes, laid out
   * one under the other, so a long explanation does not become one block of text.
   */
  description: ReactNode
  /**
   * What may be read but need not be to answer: drawn after the phrase field, so on a phone,
   * where a long dialog scrolls, the field follows what it confirms instead of sitting below.
   */
  details?: ReactNode
  confirmLabel?: string
  cancelLabel?: string
  onConfirm: () => void
  loading?: boolean
  variant?: 'default' | 'destructive'
  /**
   * When set, the confirm button stays disabled until the user retypes this exact
   * text. Use for irreversible actions (e.g. deleting a member and all their data).
   */
  confirmPhrase?: string
  /**
   * A friendly, already-formatted error message to show inside the dialog (the
   * dialog stays open so the user can read it and retry). Pass the result of
   * {@link formatApiError}; the parent owns clearing it on close/success.
   */
  error?: string
}

/**
 * Asks before an action, as Astryx's AlertDialog does (400 px, an `alertdialog`, Cancel focused
 * first since it is the harmless choice), with two things AlertDialog has no room for: a phrase to
 * retype before an irreversible action, and the error of a failed attempt, shown in place so the
 * member can retry.
 */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  details,
  confirmLabel,
  cancelLabel,
  onConfirm,
  loading,
  variant = 'destructive',
  confirmPhrase,
  error,
}: ConfirmDialogProps) {
  const { t } = useTranslation()
  const titleId = useId()
  const descriptionId = useId()
  const [typed, setTyped] = useState('')
  // The action stays pressable before the phrase is typed: pressed, it says so under the field.
  const [attempted, setAttempted] = useState(false)
  const [wasOpen, setWasOpen] = useState(open)

  // Clear any previous input each time the dialog (re)opens — adjusting state
  // during render rather than in an effect avoids a cascading-render lint error.
  if (open !== wasOpen) {
    setWasOpen(open)
    if (open) {
      setTyped('')
      setAttempted(false)
    }
  }

  // Where a keyboard is at hand the phrase field takes the focus. On a touch screen that focus would
  // open the on-screen keyboard and scroll a long dialog to the field before its title and warning
  // are read, so there the field waits for a tap, as the add-account search does.
  const [coarsePointer] = useState(() => typeof window.matchMedia === 'function'
    && window.matchMedia('(pointer: coarse)').matches)

  const phraseRequired = !!confirmPhrase
  const phraseMissing = phraseRequired && typed !== confirmPhrase

  return (
    <Dialog
      isOpen={open}
      // A click beside it must not count as an answer (purpose "form"); Escape and Cancel close
      // it. Whether it may close while the action runs is the caller's call: some let it go and
      // report the outcome in a notice.
      onOpenChange={onOpenChange}
      width={400}
      padding={6}
      purpose="form"
      role="alertdialog"
      aria-labelledby={titleId}
      aria-describedby={descriptionId}
    >
      {/* Drawn only while open: Astryx keeps a closed dialog's children in the page, and a screen
          holds many of these, whose titles and buttons would then sit hidden beside the page's
          own. A closed dialog hides at once, so nothing is seen leaving. */}
      {open && (
        <Layout
          content={
            <LayoutContent>
              <div className="flex min-w-0 flex-col gap-4">
                <div className="flex flex-col gap-2">
                  <Heading level={2} id={titleId}>{title}</Heading>
                  {typeof description === 'string'
                    ? <Text color="secondary" id={descriptionId}>{description}</Text>
                    : <div id={descriptionId} className="flex flex-col gap-3">{description}</div>}
                </div>
                {phraseRequired && (
                  <TextInput
                    label={t('common.confirmTypePrompt', { phrase: confirmPhrase })}
                    value={typed}
                    onChange={setTyped}
                    placeholder={confirmPhrase}
                    autoComplete="off"
                    // On the input itself: a data-autofocus passed through lands on the field's frame.
                    hasAutoFocus={!coarsePointer}
                    status={attempted && phraseMissing
                      ? { type: 'error', message: t('common.confirmPhraseMismatch', { phrase: confirmPhrase }) }
                      : undefined}
                  />
                )}
                {details && <div className="flex flex-col gap-3">{details}</div>}
                {/* Announced at once: the member pressed the action and waits for its outcome. */}
                {error && <Banner status="error" title={error} role="alert" />}
              </div>
            </LayoutContent>
          }
          footer={
            <LayoutFooter>
              {/* Side by side from 640 px; below, stacked at full width with the action on top, as
                  in the app's other dialogs. */}
              <div className="flex flex-col-reverse gap-3 sm:flex-row sm:justify-end [&>*]:w-full sm:[&>*]:w-auto">
                <Button
                  label={cancelLabel ?? t('common.cancel')}
                  variant="secondary"
                  onClick={() => onOpenChange(false)}
                  isDisabled={loading}
                  className="picsou-touch-hit"
                  // The harmless choice takes the focus first, unless a phrase is to be typed.
                  {...(phraseRequired ? {} : { 'data-autofocus': true })}
                />
                <Button
                  label={confirmLabel ?? t('common.delete')}
                  variant={variant === 'destructive' ? 'destructive' : 'primary'}
                  onClick={() => {
                    if (phraseMissing) {
                      setAttempted(true)
                      return
                    }
                    onConfirm()
                  }}
                  isLoading={loading}
                  className="picsou-touch-hit"
                />
              </div>
            </LayoutFooter>
          }
        />
      )}
    </Dialog>
  )
}
