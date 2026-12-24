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
import { registerImpersonationResetHandler } from '@/lib/api-client'
import { createQueryClient } from '@/lib/query-client'
import { TooltipProvider } from '@/components/ui/tooltip'
import { Toaster } from '@/components/shared/Toaster'
import { ICON_DEFAULTS } from '@/lib/icon-defaults'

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
