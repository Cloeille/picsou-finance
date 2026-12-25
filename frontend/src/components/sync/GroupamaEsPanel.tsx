import { PiggyBank } from '@phosphor-icons/react'
import { SidecarSessionPanel } from '@/components/sync/SidecarSessionPanel'

export function GroupamaEsPanel({ onConnected }: { onConnected?: () => void } = {}) {
  return (
    <SidecarSessionPanel
      provider="groupamaEs"
      translationPrefix="sync.groupamaEs"
      fieldIdPrefix="groupama-es"
      loginIcon={PiggyBank}
      unverified
      otpRetryable
      onConnected={onConnected}
    />
  )
}
