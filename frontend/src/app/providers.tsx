import { QueryClientProvider, type QueryClient } from '@tanstack/react-query'
import { IconContext } from '@phosphor-icons/react'
import { InternationalizationProvider } from '@astryxdesign/core/i18n'
import { Theme } from '@astryxdesign/core/theme'
import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { picsouTheme } from '@/astryx/picsou'
import { useDarkTheme } from '@/hooks/use-dark-theme'
import { astryxLocale } from '@/i18n/astryx'
import { readAsNewProfile } from '@/features/family/profile-switch'
import { ACCOUNT_VIEWS } from '@/features/sync/keys'
import { registerImpersonationResetHandler, registerPricesPendingHandler } from '@/lib/api-client'
import { createPendingPricesRetry } from '@/lib/pending-prices'
import { createQueryClient } from '@/lib/query-client'
import { TooltipProvider } from '@/components/ui/tooltip'
import { Toaster } from '@/components/shared/Toaster'
import { ICON_DEFAULTS } from '@/lib/icon-defaults'
import { useProfileStore } from '@/stores/profile-store'

/**
 * Astryx's theme and locale, both following the app rather than holding their own state: the
 * mode follows the `.dark` class lib/theme.ts writes, the locale the language i18next rendered.
 * As the root Theme, it also writes `data-theme` and `data-astryx-theme` on <html>, so Astryx
 * content in portals (dialogs, menus, toasts) gets the theme too.
 */
function AstryxRoot({ children }: { children: ReactNode }) {
  const dark = useDarkTheme()
  const { i18n } = useTranslation()
  const language = i18n.resolvedLanguage ?? i18n.language
  const { locale, messages } = useMemo(() => astryxLocale(language), [language])
  return (
    <InternationalizationProvider locale={locale} messages={messages}>
      <Theme theme={picsouTheme} mode={dark ? 'dark' : 'light'}>
        {children}
      </Theme>
    </InternationalizationProvider>
  )
}

export function Providers({
  children,
  queryClient: providedClient,
}: {
  children: ReactNode
  queryClient?: QueryClient
}) {
  const [defaultClient] = useState(() => providedClient ?? createQueryClient())
  const queryClient = providedClient ?? defaultClient

  useEffect(
    () => registerImpersonationResetHandler(() => {
      readAsNewProfile(queryClient)
    }),
    [queryClient],
  )

  // A page answered with yesterday's prices while the sources were slow: read it again shortly.
  // Another profile starts its own round, not where the previous one's had got to.
  const activeMemberId = useProfileStore((s) => s.activeMemberId)
  useEffect(() => {
    const priced = new Set<unknown>([...ACCOUNT_VIEWS.map(([root]) => root), 'analysis', 'family', 'real-estate', 'peer-loans', 'loan-summary'])
    const retry = createPendingPricesRetry(() =>
      // A view left meanwhile is marked stale, and read again when it is next opened.
      queryClient.invalidateQueries({ refetchType: 'active', predicate: (query) => priced.has(query.queryKey[0]) }),
    )
    const unregister = registerPricesPendingHandler(retry.note)
    return () => {
      unregister()
      retry.stop()
    }
  }, [queryClient, activeMemberId])

  return (
    <QueryClientProvider client={queryClient}>
      <AstryxRoot>
        <IconContext.Provider value={ICON_DEFAULTS}>
          <TooltipProvider>
            {children}
            <Toaster />
          </TooltipProvider>
        </IconContext.Provider>
      </AstryxRoot>
    </QueryClientProvider>
  )
}
