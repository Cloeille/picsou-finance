import { useEffect, useState } from "react"
import { createPortal } from "react-dom"
import { useDarkTheme } from "@/hooks/use-dark-theme"
import { Toaster as Sonner, type ToasterProps } from "sonner"
import { CheckCircle, Info, Warning, XCircle, CircleNotch } from '@phosphor-icons/react'

function isShowing(node: HTMLElement): boolean {
  try {
    return node.matches(":popover-open")
  } catch {
    return false
  }
}

/**
 * Keeps the notices' node where they can be seen and pressed.
 *
 * An open Astryx dialog is a modal `<dialog>` in the browser's top layer: it covers anything
 * drawn in the page, z-index or not, and leaves it inert, so a notice raised while it is open,
 * with its Undo button, would sit behind it. The node therefore moves into the latest modal to
 * open, and back once that one closes; as a manual popover it then enters the top layer again,
 * above the modal. React keeps rendering into the same node, so a notice and its timer survive
 * each move. Astryx's own toasts do the same.
 */
function useTopLayerHost(node: HTMLElement) {
  useEffect(() => {
    const canPop = node.popover === "manual"
    // The open dialogs, in the order they opened: a keypad opened over the add-account dialog is
    // the latest. Each is taken for a modal one: Picsou opens none with `show()`, and a test DOM
    // cannot tell the two apart through `:modal`.
    const modals: HTMLDialogElement[] = [...document.querySelectorAll("dialog")].filter((dialog) => dialog.open)

    const place = () => {
      for (let i = modals.length - 1; i >= 0; i--) {
        if (!modals[i].isConnected || !modals[i].open) modals.splice(i, 1)
      }
      const target = modals.at(-1) ?? document.body
      // Leaving the document hides a popover, so a move ends with it shown again, on top.
      if (node.parentNode !== target) target.appendChild(node)
      if (canPop && !isShowing(node)) node.showPopover()
    }

    const observer = new MutationObserver((records) => {
      let moved = !node.isConnected
      for (const record of records) {
        if (record.type === "attributes" && record.target instanceof HTMLDialogElement) {
          const dialog = record.target
          const at = modals.indexOf(dialog)
          if (at >= 0) modals.splice(at, 1)
          if (dialog.open) modals.push(dialog)
          moved = true
        } else if (record.type === "childList" && record.removedNodes.length > 0) {
          // A dialog unmounted while open never loses its `open` attribute.
          moved = true
        }
      }
      if (moved) place()
    })
    observer.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["open"],
    })
    place()
    return () => {
      observer.disconnect()
      node.remove()
    }
  }, [node])
}

const Toaster = ({ ...props }: ToasterProps) => {
  const dark = useDarkTheme()
  const [host] = useState(() => {
    const node = document.createElement("div")
    node.className = "picsou-toast-host"
    if (typeof node.showPopover === "function") node.popover = "manual"
    return node
  })
  useTopLayerHost(host)

  return createPortal(
    <Sonner
      theme={dark ? "dark" : "light"}
      className="toaster group"
      icons={{
        success: (
          <CheckCircle className="size-4" />
        ),
        info: (
          <Info className="size-4" />
        ),
        warning: (
          <Warning className="size-4" />
        ),
        error: (
          <XCircle className="size-4" />
        ),
        loading: (
          <CircleNotch className="size-4 animate-spin" />
        ),
      }}
      style={
        {
          "--normal-bg": "var(--popover)",
          "--normal-text": "var(--popover-foreground)",
          "--normal-border": "var(--border)",
          "--border-radius": "var(--radius)",
        } as React.CSSProperties
      }
      // Above the tab bar of phones and tablets: see --picsou-toast-bottom in index.css. The sides are
      // Sonner's own gutters, plus the camera cutout of a phone held sideways.
      offset={{ bottom: 'var(--picsou-toast-bottom)', right: 'calc(24px + env(safe-area-inset-right))' }}
      mobileOffset={{
        bottom: 'var(--picsou-toast-bottom-phone)',
        left: 'calc(16px + env(safe-area-inset-left))',
        right: 'calc(16px + env(safe-area-inset-right))',
      }}
      toastOptions={{
        classNames: {
          toast: "cn-toast",
        },
      }}
      {...props}
    />,
    host,
  )
}

export { Toaster }
