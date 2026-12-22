import { Bank } from '@phosphor-icons/react'
import { SidecarSessionPanel } from "@/components/sync/SidecarSessionPanel"

interface BienpreterPanelProps {
  onConnected?: () => void
}

/**
 * BienPrêter (real-estate crowdlending). The login is an e-mail address and a
 * password, followed by a code sent by e-mail; the sidecar keeps the attempt
 * after a wrong code, so the panel stays on the code form for another try.
 */
export function BienpreterPanel({ onConnected }: BienpreterPanelProps = {}) {
  return (
    <SidecarSessionPanel
      provider="bienpreter"
      translationPrefix="sync.bienpreter"
      fieldIdPrefix="bienpreter"
      loginIcon={Bank}
      otpRetryable
      onConnected={onConnected}
    />
  )
}
