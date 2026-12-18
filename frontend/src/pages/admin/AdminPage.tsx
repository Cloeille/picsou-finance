import { useEffect } from 'react'
import { Navigate, useLocation, useSearchParams } from 'react-router'
import { adminRedirectTarget } from '@/pages/settings/settings-sections'
import { selectIsAdvancedMode, useAppStore } from '@/stores/app-store'

/**
 * The former Administration page, kept as an address: its tabs became sections of Settings, and
 * `/admin?tab=ai` opens the AI one. Those sections wait for advanced mode, which the desktop app
 * keeps off until asked; an administrator following a link here asked for them, so it turns on.
 */
export function AdminPage() {
  const [params] = useSearchParams()
  const location = useLocation()
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const setAdvancedMode = useAppStore((s) => s.setAdvancedMode)

  useEffect(() => {
    if (!isAdvancedMode) setAdvancedMode(true)
  }, [isAdvancedMode, setAdvancedMode])

  if (!isAdvancedMode) return null
  // The state carries where Back returns to, from a page that linked here.
  return <Navigate to={adminRedirectTarget(params)} state={location.state} replace />
}
