import { createContext, useContext } from 'react'

/**
 * Where a Radix list or tooltip opened inside an Astryx dialog draws itself.
 *
 * An Astryx dialog is a modal `<dialog>` in the browser's top layer and leaves the page around it
 * inert: a Radix portal into `<body>` would open behind it, out of reach. Drawn inside the dialog
 * element, it opens above the dialog's content and takes clicks. Null outside such a dialog, where
 * the portal goes to `<body>` as before. A bridge for the Radix layers left: the shadcn lists and
 * menus, and the remote browser view of a sidecar sign-in.
 */
export const PortalContainerContext = createContext<HTMLElement | null>(null)

export function usePortalContainer(): HTMLElement | undefined {
  return useContext(PortalContainerContext) ?? undefined
}
