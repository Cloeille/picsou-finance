import { describe, expect, it } from 'vitest'
import { formatSidecarError, isLostRequest, sidecarErrorMessage } from './sidecar-errors'

const t = (key: string) => key

describe('sidecarErrorMessage', () => {
  it('explains how to unblock an investor-profile gate', () => {
    expect(sidecarErrorMessage(t, 'sync.fortuneo', 'request', 'INVESTOR_PROFILE_REQUIRED')).toBe(
      'sync.fortuneo.errors.investorProfileRequired'
    )
  })

  it('distinguishes an internal import failure from a bank outage', () => {
    expect(sidecarErrorMessage(t, 'sync.fortuneo', 'sync', 'INTERNAL_ERROR')).toBe('sync.failure.internal')
    expect(sidecarErrorMessage(t, 'sync.fortuneo', 'sync', 'UPSTREAM_UNAVAILABLE')).toBe('sync.fortuneo.errors.serverError')
  })

  it('returns null for an unknown code so callers can fall back', () => {
    expect(sidecarErrorMessage(t, 'sync.fortuneo', 'request', 'SOMETHING_NEW')).toBeNull()
    expect(sidecarErrorMessage(t, 'sync.fortuneo', 'request', null)).toBeNull()
  })
})

describe('formatSidecarError', () => {
  it('only describes a failed import when the request was a sync', () => {
    const error = { response: { status: 500, data: { code: 'INTERNAL_ERROR' } } }
    expect(formatSidecarError(t, 'sync.bnp', error)).toBe('common.errors.serverError')
    expect(formatSidecarError(t, 'sync.bnp', error, 'sync')).toBe('sync.failure.internal')
  })

  it('maps rate limiting to the dedicated message', () => {
    expect(formatSidecarError(t, 'sync.fortuneo', { response: { status: 429 } })).toBe(
      'sync.fortuneo.errors.tooManyAttempts'
    )
  })
})

it('counts as lost only a request that no answer of the backend came back for', () => {
  expect(isLostRequest(new Error('Network Error'))).toBe(true)
  // The last one is Cloudflare's.
  for (const status of [502, 504, 524]) expect(isLostRequest({ response: { status } })).toBe(true)
  for (const status of [401, 422, 500, 503]) expect(isLostRequest({ response: { status } })).toBe(false)
})

it.each(['sync.bourso', 'sync.fortuneo', 'sync.amundi', 'sync.bnp'])(
  'uses only typed diagnostics for %s, including older problem details',
  prefix => {
    expect(formatSidecarError(t, prefix, { response: { data: { detail: 'SESSION_EXPIRED' } } }))
      .toBe(`${prefix}.errors.sessionExpired`)
    expect(formatSidecarError(t, prefix, {
      response: { data: { code: 'constructor', detail: 'private bank detail' } },
    })).toBe(`${prefix}.errors.serverError`)
  },
)
