// @novnc/novnc ships untyped ESM. Only what RemoteBrowserView uses is declared.
// `_sendMouse` and `_keyboard` are private upstream; the version is pinned in package.json so it cannot move under us.
declare module '@novnc/novnc' {
  export interface RFBOptions {
    shared?: boolean
    wsProtocols?: string[]
  }

  export default class RFB extends EventTarget {
    constructor(target: HTMLElement, url: string, options?: RFBOptions)
    scaleViewport: boolean
    resizeSession: boolean
    focusOnClick: boolean
    sendKey(keysym: number, code?: string, down?: boolean): void
    _sendMouse(x: number, y: number, mask: number): void
    _keyboard: { _allKeysUp(): void }
    focus(options?: FocusOptions): void
    disconnect(): void
  }
}
