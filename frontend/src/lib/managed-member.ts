import { useAuthStore } from '@/stores/auth-store'
import { useProfileStore } from '@/stores/profile-store'

/**
 * The managed member an admin is viewing, or null. Only admins may impersonate (the backend
 * ignores the override for non-admins and rejects it for activated members), so gating on role
 * keeps a stale persisted activeMemberId from ever scoping a regular member's requests.
 * One rule for the REST interceptor and for the WebSocket URL of the AMEX remote view.
 */
export function managedMemberId(): number | null {
  const { activeMemberId } = useProfileStore.getState()
  const isAdmin = useAuthStore.getState().user?.role === 'ADMIN'
  return isAdmin && activeMemberId ? activeMemberId : null
}
