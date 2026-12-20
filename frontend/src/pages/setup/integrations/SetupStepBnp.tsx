import { BnpParibasLogo } from '../components/IntegrationLogos'
import { AcknowledgeStep } from './AcknowledgeStep'

export function SetupStepBnp() {
  return <AcknowledgeStep integration="bnp" logo={BnpParibasLogo} copy="bnp" />
}
