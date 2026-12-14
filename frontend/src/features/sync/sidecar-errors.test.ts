import { describe, expect, it } from 'vitest'
import { formatSidecarError, sidecarErrorMessage } from './sidecar-errors'

const t = (key: string) => key

describe('sidecarErrorMessage', () => {
  it('explains how to unblock an investor-profile gate', () => {
    expect(sidecarErrorMessage(t, 'sync.fortuneo', 'INVESTOR_PROFILE_REQUIRED')).toBe(
      'sync.fortuneo.errors.investorProfileRequired'
    )
  })

  it('distinguishes an internal import failure from a bank outage', () => {
    expect(sidecarErrorMessage(t, 'sync.fortuneo', 'INTERNAL_ERROR')).toBe('sync.failure.internal')
    expect(sidecarErrorMessage(t, 'sync.fortuneo', 'UPSTREAM_UNAVAILABLE')).toBe('sync.fortuneo.errors.serverError')
  })

  it('returns null for an unknown code so callers can fall back', () => {
    expect(sidecarErrorMessage(t, 'sync.fortuneo', 'SOMETHING_NEW')).toBeNull()
    expect(sidecarErrorMessage(t, 'sync.fortuneo', null)).toBeNull()
  })
})

describe('formatSidecarError', () => {
  it('maps rate limiting to the dedicated message', () => {
    expect(formatSidecarError(t, 'sync.fortuneo', { response: { status: 429 } })).toBe(
      'sync.fortuneo.errors.tooManyAttempts'
    )
  })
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
