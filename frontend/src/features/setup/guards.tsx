import { useState } from 'react'
import { Navigate, useMatch } from 'react-router'
import { useSetupStatus } from './hooks'
import { RouteSpinner } from '@/components/shared/RouteFallback'
import { useAppStore } from '@/stores/app-store'

/**
 * Wraps every post-setup route (including `/login` and `/login/mfa`). Before Picsou is
 * fully configured, it redirects to {@code /setup} so the admin can finish the wizard. In demo
 * mode we skip the check entirely — the demo bundle has its own fake state.
 *
 * We intentionally gate on the status query, not on a synchronous flag:
 * a second browser tab that just completed setup elsewhere should unlock
 * this tab on the next status refetch without a full page reload.
 */
export function RequireSetup({ children }: { children: React.ReactNode }) {
  const demoMode = useAppStore(s => s.demoMode)
  const { data, isLoading, error } = useSetupStatus(!demoMode)

  if (demoMode) return <>{children}</>
  if (isLoading) return <RouteSpinner />

  // If the status endpoint itself fails (e.g. backend down), let the error
  // boundaries / connectivity banner handle it — don't loop to /setup.
  if (error && !data) return <>{children}</>

  if (data?.needsSetup) return <Navigate to="/setup" replace />

  return <>{children}</>
}

/**
 * Inverse guard. While setup is in progress, keep the user on the wizard
 * even if they bookmarked a deep route like {@code /setup/integrations}.
 * Once complete, bounce them to the dashboard — the wizard's post-complete
 * endpoints return 410 Gone and rendering the old cards would just throw.
 *
 * Exception: when the user arrives on {@code /setup/done} while setup is
 * still needed, keep the Done screen mounted after {@code POST /complete}
 * flips {@code needsSetup} to {@code false} so auto-login, the summary, and
 * the CTA can finish before navigating away. Direct visits to
 * {@code /setup/done} after setup is already complete still redirect to
 * {@code /}.
 */
export function SetupOnly({ children }: { children: React.ReactNode }) {
  const demoMode = useAppStore(s => s.demoMode)
  const onDone = useMatch('/setup/done') !== null
  const { data, isLoading } = useSetupStatus(!demoMode)
  const [holdingDone, setHoldingDone] = useState(false)

  if (onDone && data?.needsSetup && !holdingDone) {
    setHoldingDone(true)
  } else if (!onDone && holdingDone) {
    setHoldingDone(false)
  }

  if (demoMode) return <Navigate to="/" replace />
  if (isLoading) return <RouteSpinner />
  if (data && !data.needsSetup && !(onDone && holdingDone)) {
    return <Navigate to="/" replace />
  }

  return <>{children}</>
}
