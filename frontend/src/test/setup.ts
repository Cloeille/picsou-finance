import { afterEach } from 'vitest'

// jsdom 31 declares <dialog> but implements none of it, while Astryx's Dialog opens and closes
// one through `open`, `showModal()` and `close()`. These stand-ins do what a browser does to the
// element (the attribute, the `close` event); the top layer, the focus trap and the backdrop are
// the browser's own and are covered by the e2e tests.
if (typeof HTMLDialogElement !== 'undefined') {
  const proto = HTMLDialogElement.prototype
  if (!('open' in proto)) {
    Object.defineProperty(proto, 'open', {
      configurable: true,
      get(this: HTMLDialogElement) {
        return this.hasAttribute('open')
      },
      set(this: HTMLDialogElement, value: boolean) {
        this.toggleAttribute('open', Boolean(value))
      },
    })
  }
  proto.show ??= function show(this: HTMLDialogElement) {
    this.open = true
  }
  proto.showModal ??= function showModal(this: HTMLDialogElement) {
    this.open = true
  }
  proto.close ??= function close(this: HTMLDialogElement, returnValue?: string) {
    if (!this.open) return
    if (returnValue !== undefined) this.returnValue = returnValue
    this.open = false
    this.dispatchEvent(new Event('close'))
  }
}

// Astryx speaks a field's error through two live regions it adds to <body> once and keeps, as a
// page does. Between tests they would carry one test's message into the next, where a lookup of
// the page's alert finds the stale region first. Each test starts from an empty body instead;
// Astryx attaches the regions again on its next message. A file that runs under Node (the Vite
// config's own test) has no document to clean.
afterEach(() => {
  if (typeof document === 'undefined') return
  for (const region of document.querySelectorAll('[data-astryx-live-region]')) {
    region.textContent = ''
    region.remove()
  }
})
