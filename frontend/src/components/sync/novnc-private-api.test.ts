import { describe, expect, it } from 'vitest'
import RFB from '@novnc/novnc'

// RemoteBrowserView sends wheel events through noVNC's private `_sendMouse` (types/novnc.d.ts).
// This runs against the installed package, not a mock: a version bump that renames or removes it fails here.
describe('@novnc/novnc private API used by RemoteBrowserView', () => {
  it('still has _sendMouse on RFB.prototype', () => {
    expect(typeof (RFB.prototype as unknown as Record<string, unknown>)._sendMouse).toBe('function')
  })
})
