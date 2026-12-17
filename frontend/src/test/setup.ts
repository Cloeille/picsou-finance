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
