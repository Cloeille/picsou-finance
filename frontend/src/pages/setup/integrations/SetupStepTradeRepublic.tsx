import { TradeRepublicLogo } from '../components/IntegrationLogos'
import { AcknowledgeStep } from './AcknowledgeStep'

export function SetupStepTradeRepublic() {
  return <AcknowledgeStep integration="traderepublic" logo={TradeRepublicLogo} copy="tr" />
}
