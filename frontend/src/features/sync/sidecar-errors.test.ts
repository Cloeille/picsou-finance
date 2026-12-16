import { AxiosError } from 'axios'
import { describe, expect, it } from 'vitest'
import { formatSidecarError, sidecarErrorMessage } from './sidecar-errors'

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
  it.each(['ERR_NETWORK', 'ECONNABORTED', 'ETIMEDOUT'])('identifies an unanswered Picsou request (%s)', code => {
    const error = new AxiosError('private request details', code)
    expect(formatSidecarError(t, 'sync.groupamaEs', error)).toBe('common.errors.network')
    expect(formatSidecarError(t, 'sync.bnp', error, 'sync')).toBe('common.errors.network')
  })

  it('keeps a local error or cancellation on the existing fallback', () => {
    for (const error of [{ code: 'ERR_NETWORK' }, new Error('local'), new AxiosError('aborted', 'ERR_CANCELED')]) {
      expect(formatSidecarError(t, 'sync.groupamaEs', error)).toBe('sync.groupamaEs.errors.serverError')
    }
  })

  it('attributes a 502 to the bank only with a recognized bank error', () => {
    const failure = (code?: string) => ({ response: { status: 502, data: { code, detail: 'private bank detail' } } })
    expect(formatSidecarError(t, 'sync.groupamaEs', failure())).toBe('common.errors.serverError')
    expect(formatSidecarError(t, 'sync.groupamaEs', failure('NEW_CODE'))).toBe('common.errors.serverError')
    expect(formatSidecarError(t, 'sync.groupamaEs', failure('UPSTREAM_UNAVAILABLE'))).toBe('sync.groupamaEs.errors.serverError')
  })

  it('keeps existing provider messages for unrecognized server errors', () => {
    const error = { response: { status: 500, data: { code: 'NEW_CODE', detail: 'private bank detail' } } }
    expect(formatSidecarError(t, 'sync.groupamaEs', error)).toBe('common.errors.serverError')
    for (const prefix of ['sync.bnp', 'sync.caisseEpargne', 'sync.amundi']) {
      expect(formatSidecarError(t, prefix, error)).toBe(`${prefix}.errors.serverError`)
    }
  })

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
