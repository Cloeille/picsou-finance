import { Navigate, useLocation } from 'react-router'

/**
 * Sends a moved address to its new place, keeping its `#anchor`: a link to the former
 * `/budget/settings#rules` still lands on the rules, now in Settings. `replace`, so Back does
 * not return to an address that only redirects.
 */
export function KeepHashRedirect({ to }: { to: string }) {
  const { hash } = useLocation()
  return <Navigate to={`${to}${hash}`} replace />
}
