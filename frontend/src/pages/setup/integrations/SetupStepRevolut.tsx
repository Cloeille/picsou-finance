import { RevolutLogo } from '../components/IntegrationLogos'
import { AcknowledgeStep } from './AcknowledgeStep'

export function SetupStepRevolut() {
  return <AcknowledgeStep integration="revolut" logo={RevolutLogo} copy="revolut" />
}
