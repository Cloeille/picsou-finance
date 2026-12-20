import { useEffect, useRef } from 'react'

/**
 * The focus for a form that opens in place of the button that asked for it ("Add a wallet"):
 * the button is gone once clicked, so the focus would fall to the page. It goes to the form's
 * first choice instead, and back to the button when the form closes (cancelled or done).
 */
export function useInlineFormFocus(open: boolean) {
  const openerRef = useRef<HTMLButtonElement>(null)
  const formRef = useRef<HTMLDivElement>(null)
  const wasOpen = useRef(open)

  useEffect(() => {
    if (open === wasOpen.current) return
    wasOpen.current = open
    if (open) {
      // The checked segment of a choice, a list's trigger or a field: never a segment the
      // member did not pick, which a plain `button` would find first.
      formRef.current
        ?.querySelector<HTMLElement>('[role="radio"][aria-checked="true"], [role="combobox"], input:not([type="hidden"])')
        ?.focus()
    } else {
      openerRef.current?.focus()
    }
  }, [open])

  return { openerRef, formRef }
}
