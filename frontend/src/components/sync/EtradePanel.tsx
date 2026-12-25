import { useMemo } from 'react'
import { Bank } from '@phosphor-icons/react'
import { SidecarSessionPanel } from "@/components/sync/SidecarSessionPanel"
import { etradeApi } from "@/features/sync/api"
import { remoteViewport } from "@/components/sync/remote-browser-viewport"

interface EtradePanelProps {
  onConnected?: () => void
}

export function EtradePanel({ onConnected }: EtradePanelProps = {}) {
  const webview = useMemo(
    () => ({
      start: () => etradeApi.startWebview(remoteViewport()),
      getStatus: (processId: string) => etradeApi.getWebviewStatus(processId),
      cancel: (processId: string) => etradeApi.cancelWebview(processId),
    }),
    [],
  )
  return (
    <SidecarSessionPanel
      provider="etrade"
      translationPrefix="sync.etrade"
      fieldIdPrefix="etrade"
      loginIcon={Bank}
      webview={webview}
      remoteViewPath="/api/etrade/webview/view"
      onConnected={onConnected}
    />
  )
}
