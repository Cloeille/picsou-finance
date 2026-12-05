import { useQuery } from '@tanstack/react-query'
import { oauthConsentApi, type GetConsentInfoParams } from './api'

export function useConsentInfo({ clientId, scope, state }: GetConsentInfoParams) {
  return useQuery({
    queryKey: ['oauthConsentInfo', clientId, scope, state],
    queryFn: () => oauthConsentApi.getConsentInfo({ clientId, scope, state }),
    enabled: !!clientId,
    retry: false,
  })
}
