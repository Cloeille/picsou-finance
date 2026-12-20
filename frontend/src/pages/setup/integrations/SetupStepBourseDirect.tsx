import { BourseDirectLogo } from '../components/IntegrationLogos'
import { AcknowledgeStep } from './AcknowledgeStep'

export function SetupStepBourseDirect() {
  return <AcknowledgeStep integration="boursedirect" logo={BourseDirectLogo} copy="bourseDirect" />
}
