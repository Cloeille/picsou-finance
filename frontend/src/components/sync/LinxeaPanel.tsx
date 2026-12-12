import { EnvelopeSimple } from '@phosphor-icons/react'
import { SidecarSessionPanel } from "@/components/sync/SidecarSessionPanel"

interface LinxeaPanelProps {
  onConnected?: () => void
}

/** Linxea assurance vie and PER; the e-mail code is asked only on a device Linxea does not remember. */
export function LinxeaPanel({ onConnected }: LinxeaPanelProps = {}) {
  return (
    <SidecarSessionPanel
      provider="linxea"
      translationPrefix="sync.linxea"
      fieldIdPrefix="linxea"
      loginIcon={EnvelopeSimple}
      otpRetryable
      rememberCredentials
      onConnected={onConnected}
    />
  )
}
