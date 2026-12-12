/** Height of the title bar above the remote screen, which covers the whole window. */
export const HEADER_PX = 56
/** Height reserved under the remote screen for the text input row and the hint. */
const INPUT_BAR_PX = 110

export interface RemoteViewport {
  width: number
  height: number
}

/**
 * Size of the remote browser screen: the remote view covers the whole window,
 * so it is the window minus the title bar and the input bar. Sent to the server when the attempt
 * starts, and used once to size the canvas.
 */
export function remoteViewport(): RemoteViewport {
  return {
    width: window.innerWidth,
    height: Math.max(1, window.innerHeight - HEADER_PX - INPUT_BAR_PX),
  }
}
