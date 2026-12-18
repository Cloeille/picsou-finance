import { useEffect, useState } from 'react'
import { useSearchParams } from 'react-router'

/** One-shot parameters the IdP round trips (re-authentication, linking) land back on Settings with. */
const RETURN_PARAMS = ['resume', 'ssoError', 'sso'] as const

export type Arrival<A> =
  | { kind: 'none' }
  | { kind: 'ssoError'; code: string }
  | { kind: 'linked' }
  | { kind: 'resume'; action: A }

function readArrival<A>(params: URLSearchParams, parseResume: (value: string | null) => A | null): Arrival<A> {
  const code = params.get('ssoError')
  // A refused round trip never resumes the action it was meant to unlock.
  if (code) return { kind: 'ssoError', code }
  if (params.get('sso') === 'linked') return { kind: 'linked' }
  const action = parseResume(params.get('resume'))
  return action ? { kind: 'resume', action } : { kind: 'none' }
}

/**
 * How the member came back to the section from the sign-in provider, read once when the section
 * mounts. The section that started the round trip is the one the address opens (see
 * `requestedSection`), so only it reads the parameters; it then drops them, and a reload cannot
 * replay the action.
 */
export function useReturnArrival<A>(parseResume: (value: string | null) => A | null): Arrival<A> {
  const [searchParams, setSearchParams] = useSearchParams()
  const [arrival] = useState(() => readArrival(searchParams, parseResume))

  useEffect(() => {
    if (!RETURN_PARAMS.some(name => searchParams.has(name))) return
    setSearchParams(params => {
      RETURN_PARAMS.forEach(name => params.delete(name))
      return params
    }, { replace: true })
  }, [searchParams, setSearchParams])

  return arrival
}
