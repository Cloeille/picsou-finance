import { expect, it } from 'vitest'
import { isLostRequest } from './sidecar-errors'

it('counts as lost only a request that no answer of the backend came back for', () => {
  expect(isLostRequest(new Error('Network Error'))).toBe(true)
  // The last one is Cloudflare's.
  for (const status of [502, 504, 524]) expect(isLostRequest({ response: { status } })).toBe(true)
  for (const status of [401, 422, 500, 503]) expect(isLostRequest({ response: { status } })).toBe(false)
})
