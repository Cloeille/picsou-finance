import { EnvelopeSimple } from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { SidecarSessionPanel } from "@/components/sync/SidecarSessionPanel"

interface NatixisPanelProps {
  onConnected?: () => void
}

/** Natixis Interépargne employee savings; the code arrives by SMS, e-mail or voice call, never an app push. */
export function NatixisPanel({ onConnected }: NatixisPanelProps = {}) {
  const { t } = useTranslation()
  return (
    <SidecarSessionPanel
      provider="natixis"
      translationPrefix="sync.natixis"
      fieldIdPrefix="natixis"
      loginIcon={EnvelopeSimple}
      otpRetryable
      extraInput={{
        id: "companyNumber",
        label: t("sync.natixis.companyNumber"),
        hint: t("sync.natixis.companyNumberHint"),
        inputMode: "numeric",
        maxLength: 15,
        digitsOnly: true,
      }}
      onConnected={onConnected}
    />
  )
}
