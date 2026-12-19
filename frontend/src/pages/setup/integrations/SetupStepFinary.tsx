import { FinaryLogo } from '../components/IntegrationLogos'
import { AcknowledgeStep } from './AcknowledgeStep'

export function SetupStepFinary() {
  return <AcknowledgeStep integration="finary" logo={FinaryLogo} copy="finary" />
}
