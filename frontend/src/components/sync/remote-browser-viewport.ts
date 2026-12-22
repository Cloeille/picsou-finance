/** Height of the title bar above the remote screen on a PC. A phone has no title bar. */
export const HEADER_PX = 56

function coarsePointer(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia('(pointer: coarse)').matches
}

/** The title bar's height: none on a phone, where every pixel goes to the remote page. */
export function headerPx(): number {
  return coarsePointer() ? 0 : HEADER_PX
}

export interface RemoteViewport {
  width: number
  height: number
}

/**
 * Size of the remote browser screen: the remote view covers the whole window,
 * so it is the window minus the title bar. Nothing else is reserved: the phone's keyboard bar
 * floats over the screen, and a pointer-driven device has no bar. Sent to the server when the
 * attempt starts, and used to size the canvas.
 */
export function remoteViewport(): RemoteViewport {
  // The layout viewport, not `innerWidth`: iOS shrinks `innerWidth` while the page is zoomed in
  // (it zooms by itself on a focused small input), and the remote screen would then be too small.
  // Capped at the sidecar's largest start size: noVNC resizes the remote desktop to this box, and a
  // 4K window would otherwise grow Xvnc and Firefox past the container's memory budget.
  const root = document.documentElement
  return {
    width: Math.min(MAX_WIDTH, root.clientWidth || window.innerWidth),
    height: Math.min(MAX_HEIGHT, Math.max(1, (root.clientHeight || window.innerHeight) - headerPx())),
  }
}

/** The sidecar's `WIDTH_RANGE` / `HEIGHT_RANGE` upper bounds (`services/amex-auth/remote.py`). */
export const MAX_WIDTH = 1920
export const MAX_HEIGHT = 1200

/**
 * The remote size once the window changed. With a fine pointer (PC) it follows every change. With a
 * coarse pointer (phone) a change of height alone is the soft keyboard opening or the URL bar sliding:
 * the previous size is kept, so the remote session is not resized under the user's fingers. A change
 * of width is a rotation: the height is then read from the window at that moment.
 */
export function followWindow(previous: RemoteViewport, coarsePointer: boolean): RemoteViewport {
  const next = remoteViewport()
  if (coarsePointer && next.width === previous.width) return previous
  return next.width === previous.width && next.height === previous.height ? previous : next
}
