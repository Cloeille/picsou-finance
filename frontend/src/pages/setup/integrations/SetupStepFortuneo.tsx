import { FortuneoLogo } from '../components/IntegrationLogos'
import { AcknowledgeStep } from './AcknowledgeStep'

export function SetupStepFortuneo() {
  return <AcknowledgeStep integration="fortuneo" logo={FortuneoLogo} copy="fortuneo" blocksOnError />
}
