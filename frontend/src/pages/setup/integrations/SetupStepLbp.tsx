import { LaBanquePostaleLogo } from '../components/IntegrationLogos'
import { AcknowledgeStep } from './AcknowledgeStep'

export function SetupStepLbp() {
  return <AcknowledgeStep integration="lbp" logo={LaBanquePostaleLogo} copy="lbp" blocksOnError />
}
