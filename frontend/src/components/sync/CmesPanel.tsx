import { Briefcase } from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { SidecarSessionPanel } from "@/components/sync/SidecarSessionPanel"

interface CmesPanelProps {
  onConnected?: () => void
}

/**
 * Crédit Mutuel and CIC Épargne Salariale: one platform on two hosts, each with its own accounts,
 * so the login adds which site it is for.
 */
export function CmesPanel({ onConnected }: CmesPanelProps = {}) {
  const { t } = useTranslation()
  return (
    <SidecarSessionPanel
      provider="cmes"
      translationPrefix="sync.cmes"
      fieldIdPrefix="cmes"
      loginIcon={Briefcase}
      extraField={{
        id: "bank",
        label: t("sync.cmes.site"),
        defaultValue: "CREDIT_MUTUEL",
        // Brand names and hosts, the same in every language.
        options: [
          { value: "CREDIT_MUTUEL", label: "Crédit Mutuel (creditmutuel-ere.fr)" },
          { value: "CIC", label: "CIC (cic-ere.fr)" },
        ],
      }}
      appPush
      otpRetryable
      onConnected={onConnected}
    />
  )
}
