import { Children, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { DialogHeader } from '@astryxdesign/core/Dialog'
import { Layout, LayoutContent, LayoutFooter } from '@astryxdesign/core/Layout'
import { PortalContainerContext } from '@/lib/portal-container'
import { cn } from '@/lib/utils'

/**
 * A dialog's actions: side by side at the end from 640 px; below, stacked at full width with the
 * primary action on top, where the thumb reaches it first. The primary action comes last.
 */
export function DialogActions({ children }: { children: ReactNode }) {
  return (
    <div className="flex flex-col-reverse gap-3 sm:flex-row sm:justify-end [&>*]:w-full sm:[&>*]:w-auto">
      {children}
    </div>
  )
}

interface DialogLayoutProps {
  title: ReactNode
  subtitle?: ReactNode
  /**
   * Draws the close button. Left out while the dialog may not be closed: one-time codes on screen
   * that the member has not yet said they kept.
   */
  onClose?: () => void
  /** The buttons, usually in `DialogActions`. None for a flow whose steps carry their own. */
  footer?: ReactNode
  /**
   * The content takes the dialog's whole height, for a list that scrolls under controls that
   * stay in place; the dialog then needs a fixed height.
   */
  fill?: boolean
  /** What a failed action said, in words, under the content. */
  error?: string | null
  /**
   * The step a dialog of several steps is on. When it changes, the focus goes back to the title:
   * the button that moved on is gone, and the focus would otherwise fall out of the dialog.
   */
  step?: string
  /** None for a question its title and subtitle ask in full. */
  children?: ReactNode
}

/**
 * The inside of an Astryx `Dialog`: its title and close button, the content, which scrolls when it
 * is longer than the screen, and the actions, which stay in view.
 */
export function DialogLayout({ title, subtitle, onClose, footer, fill = false, error, step, children }: DialogLayoutProps) {
  const contentRef = useRef<HTMLDivElement>(null)
  const hasBody = Children.toArray(children).length > 0 || Boolean(error)
  const shownStep = useRef(step)
  // The dialog element, for the Radix lists still drawn inside a dialog to open in it.
  const [dialogElement, setDialogElement] = useState<HTMLElement | null>(null)
  useLayoutEffect(() => setDialogElement(contentRef.current?.closest('dialog') ?? null), [])
  useEffect(() => {
    if (step === shownStep.current) return
    shownStep.current = step
    const dialog = contentRef.current?.closest('dialog')
    // A step that puts the focus in a field of its own, a search, keeps it there.
    const focused = dialog?.ownerDocument.activeElement
    if (focused && focused !== dialog && dialog?.contains(focused)) return
    // Astryx draws the title as a focusable h2 (tabIndex -1), the one it focuses on opening.
    dialog?.querySelector<HTMLElement>('h2[tabindex="-1"]')?.focus()
  }, [step])

  return (
    <PortalContainerContext.Provider value={dialogElement}>
      <Layout
        header={
          <DialogHeader
            title={title}
            subtitle={subtitle}
            onOpenChange={onClose ? (open) => { if (!open) onClose() } : undefined}
          />
        }
        content={hasBody ? (
          <LayoutContent>
            <div ref={contentRef} data-slot="dialog-body" className={cn('flex min-w-0 flex-col gap-5', fill && 'h-full min-h-0')}>
              {children}
              {/* Under the content, where the eye goes after pressing the action; announced at once,
                  since the member waits for that outcome. */}
              {error && <Banner status="error" title={error} role="alert" />}
            </div>
          </LayoutContent>
        ) : (
          // A question alone (its title and subtitle say it all): no padded empty body between
          // them and the buttons. The empty element keeps the dialog within reach of the ref.
          <div ref={contentRef} />
        )}
        footer={footer ? <LayoutFooter>{footer}</LayoutFooter> : undefined}
      />
    </PortalContainerContext.Provider>
  )
}

interface DialogFormProps {
  title: ReactNode
  subtitle?: ReactNode
  onClose: () => void
  /** May return the save's promise: the focus then waits for it, as react-hook-form's checks do. */
  onSubmit: () => void | Promise<unknown>
  submitLabel: string
  submitting?: boolean
  /** False only when there is nothing to save (nothing changed, nothing to act on): the button is
      greyed out then. A missing or wrong entry never greys it out: `onSubmit` refuses it and the
      field says why under it. */
  canSubmit?: boolean
  /** What a failed save said, in words; the dialog stays open on it so the member can retry. */
  error?: string | null
  children: ReactNode
}

/**
 * A form in an Astryx `Dialog`: the fields, then Cancel and the action. Enter in a field submits,
 * as in any form.
 *
 * Drawn by the component that owns the fields' state, itself mounted only while the dialog is
 * open, so each opening starts from the saved values rather than the last attempt's.
 */
export function DialogForm({
  title,
  subtitle,
  onClose,
  onSubmit,
  submitLabel,
  submitting = false,
  canSubmit = true,
  error,
  children,
}: DialogFormProps) {
  const { t } = useTranslation()
  return (
    // `contents`: the form draws no box, so the Layout still fills the dialog and keeps its
    // header and footer in place while the fields scroll between them.
    <form
      className="contents"
      noValidate
      onSubmit={(e) => {
        e.preventDefault()
        // Enter in a field submits too, even while there is nothing to save or the save is under
        // way: nothing is sent then.
        if (!canSubmit || submitting) return
        // A refused entry takes the focus to the first field it marked, so a keyboard or screen
        // reader user lands on what to fix. The fields re-render before the next frame.
        const form = e.currentTarget
        const focusFirstInvalid = () =>
          requestAnimationFrame(() => form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus())
        void Promise.resolve(onSubmit()).then(focusFirstInvalid, (err: unknown) => {
          focusFirstInvalid()
          throw err
        })
      }}
    >
      <DialogLayout
        title={title}
        subtitle={subtitle}
        onClose={onClose}
        error={error}
        footer={
          <DialogActions>
            <Button label={t('common.cancel')} variant="secondary" onClick={onClose} className="picsou-touch-hit" />
            <Button
              type="submit"
              label={submitLabel}
              variant="primary"
              isDisabled={!canSubmit}
              isLoading={submitting}
              className="picsou-touch-hit"
            />
          </DialogActions>
        }
      >
        {children}
      </DialogLayout>
    </form>
  )
}
