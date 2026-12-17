/**
 * Options for a check that a field's message is gone. Astryx also speaks the message through a
 * live region (one on <body>, one inside an open dialog) that keeps the words until its own timer
 * clears them, so only what the page shows is searched: `queryByText(text, SHOWN)`.
 */
export const SHOWN = {
  ignore: 'script, style, [data-astryx-live-region], [data-astryx-modal-live-region]',
}
