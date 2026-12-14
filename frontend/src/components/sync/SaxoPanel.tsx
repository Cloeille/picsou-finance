import { ChartLineUp } from '@phosphor-icons/react'
import { SidecarSessionPanel } from '@/components/sync/SidecarSessionPanel'

interface SaxoPanelProps {
  onConnected?: () => void
}

/** SaxoInvestor: identifier and password, then a code (SMS or authenticator) or an approval in the Saxo app. */
export function SaxoPanel({ onConnected }: SaxoPanelProps = {}) {
  return (
    <SidecarSessionPanel
      provider="saxo"
      translationPrefix="sync.saxo"
      fieldIdPrefix="saxo"
      loginIcon={ChartLineUp}
      appPush
      otpRetryable
      otpLength={6}
      onConnected={onConnected}
    />
  )
}
