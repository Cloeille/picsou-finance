import { Bank } from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { SidecarSessionPanel } from "@/components/sync/SidecarSessionPanel"
import { CicAccountSelection } from "./CicAccountSelection"

interface CicPanelProps {
  onConnected?: () => void
  /** Start the stored-credentials reconnect on arrival (the Sync-all row sent the user here for it). */
  autoReconnect?: boolean
  onAutoReconnectStarted?: () => void
}

/**
 * CIC and Crédit Mutuel online banking: the livrets and the PEL the PSD2 connection does not
 * expose. Both banks run the same site, so the login only adds which one it is for.
 */
export function CicPanel({ onConnected, autoReconnect, onAutoReconnectStarted }: CicPanelProps = {}) {
  const { t } = useTranslation()
  return (
    <SidecarSessionPanel
      provider="cic"
      renderAccountSettings={({ syncStatus, lastSyncCompletedAt }) => (
        <CicAccountSelection attempt={`${syncStatus}/${lastSyncCompletedAt}`} />
      )}
      translationPrefix="sync.cic"
      fieldIdPrefix="cic"
      loginIcon={Bank}
      extraField={{
        id: "bank",
        label: t("sync.cic.bank"),
        defaultValue: "CIC",
        // Brand names, the same in every language.
        options: [
          { value: "CIC", label: "CIC" },
          { value: "CREDIT_MUTUEL", label: "Crédit Mutuel" },
        ],
      }}
      appPush
      otpRetryable
      autoReconnect={autoReconnect}
      onAutoReconnectStarted={onAutoReconnectStarted}
      onConnected={onConnected}
    />
  )
}
