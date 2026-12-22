import { describe, expect, it } from 'vitest'
import RFB from '@novnc/novnc'
import keyboardSource from '../../../node_modules/@novnc/novnc/core/input/keyboard.js?raw'
import rfbSource from '../../../node_modules/@novnc/novnc/core/rfb.js?raw'

// RemoteBrowserView sends wheel events through noVNC's private `_sendMouse`, and releases the held
// modifier before a PC paste through `rfb._keyboard._allKeysUp` (types/novnc.d.ts).
// This runs against the installed package, not a mock: a version bump that renames or removes either fails here.
describe('@novnc/novnc private API used by RemoteBrowserView', () => {
  it('still has _sendMouse on RFB.prototype', () => {
    expect(typeof (RFB.prototype as unknown as Record<string, unknown>)._sendMouse).toBe('function')
  })

  it('still keeps its Keyboard in _keyboard, with an _allKeysUp method', () => {
    // The Keyboard class is not exported by the package, so its source is read instead.
    expect(rfbSource).toMatch(/this\._keyboard = new Keyboard\(/)
    expect(keyboardSource).toMatch(/^\s+_allKeysUp\(\) \{/m)
  })
})
