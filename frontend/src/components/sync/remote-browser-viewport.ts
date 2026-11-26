/** Height reserved under the remote screen for the text input row and the hint. */
const INPUT_BAR_PX = 110

export interface RemoteViewport {
  width: number
  height: number
}

/**
 * Size of the remote browser screen: the visible width of the page and the
 * visible height minus the input bar. Sent to the server when the attempt
 * starts, and used once to size the canvas.
 */
export function remoteViewport(): RemoteViewport {
  return {
    width: window.innerWidth,
    height: Math.max(1, window.innerHeight - INPUT_BAR_PX),
  }
}
