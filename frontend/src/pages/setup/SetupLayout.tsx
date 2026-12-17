import { Outlet, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useEffect } from 'react'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Step, Stepper } from '@astryxdesign/core/Stepper'
import { PicsouWordmark } from '@/components/shared/PicsouWordmark'
import { SUPPORTED_LOCALES, resolveLocale } from '@/i18n/locales'
import { useSetupStatus } from '@/features/setup/hooks'
import { useAppStore } from '@/stores/app-store'

const MAIN_STEPS: { path: string; i18nKey: string }[] = [
  { path: '/setup', i18nKey: 'setup.steps.hello' },
  { path: '/setup/admin', i18nKey: 'setup.steps.admin' },
  { path: '/setup/security', i18nKey: 'setup.steps.security' },
  { path: '/setup/integrations', i18nKey: 'setup.steps.integrations' },
  { path: '/setup/done', i18nKey: 'setup.steps.done' },
]

/** The step a path belongs to: the longest prefix, so /setup/integrations/enablebanking is Integrations. */
function setupStepIndex(pathname: string): number {
  const match = [...MAIN_STEPS]
    .sort((a, b) => b.path.length - a.path.length)
    .find((s) => pathname === s.path || pathname.startsWith(`${s.path}/`))
  return match ? MAIN_STEPS.indexOf(match) : 0
}

/**
 * Shell for every setup route: the wordmark and the language on one row, then the five steps by
 * name, so the person installing Picsou sees what comes next rather than a count. The step comes
 * from the address, so a refresh keeps it. The desktop app has a single local step: no steps.
 */
export function SetupLayout() {
  const { t, i18n } = useTranslation()
  const location = useLocation()
  const demoMode = useAppStore((s) => s.demoMode)
  const { data: setupStatus } = useSetupStatus(!demoMode)
  const isDesktopMode = Boolean(setupStatus?.desktopMode)
  const activeStep = setupStepIndex(location.pathname)

  useEffect(() => {
    // Preload the handwritten face of the Hello greeting only on setup routes: the rest of the
    // app never pays for it (DESIGN.md, the Two-Family Rule's one exception).
    const id = 'picsou-setup-font-preload'
    if (document.getElementById(id)) return
    const link = document.createElement('link')
    link.id = id
    link.rel = 'preload'
    link.as = 'font'
    link.type = 'font/woff2'
    link.crossOrigin = 'anonymous'
    link.href = '/fonts/HomemadeApple-Regular.woff2'
    document.head.appendChild(link)
  }, [])

  const activeLanguage = resolveLocale(i18n.language).code
  const isTopAlignedStep = location.pathname.startsWith('/setup/integrations')

  return (
    <div className="flex min-h-dvh flex-col bg-background">
      <a
        href="#setup-main"
        className="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-[60] focus:inline-flex focus:h-10 focus:items-center focus:rounded-lg focus:bg-primary focus:px-6 focus:text-sm focus:font-medium focus:text-primary-foreground"
      >
        {t('setup.a11y.skipToContent')}
      </a>

      <header className="mx-auto flex w-full max-w-3xl flex-col gap-5 px-5 pt-5 sm:px-8 sm:pt-8">
        <div className="flex items-center justify-between gap-4">
          <PicsouWordmark className="h-7" />
          <SegmentedControl
            label={t('setup.intro.language')}
            value={activeLanguage}
            onChange={(code) => void i18n.changeLanguage(code)}
            size="sm"
          >
            {SUPPORTED_LOCALES.map((locale) => (
              <SegmentedControlItem key={locale.code} value={locale.code} label={locale.label} />
            ))}
          </SegmentedControl>
        </div>
        {!isDesktopMode && (
          // Below 5 × 112 px the steps fold into the current one's name over the track.
          <Stepper
            activeStep={activeStep}
            label={t('setup.progress.bar', { current: activeStep + 1, total: MAIN_STEPS.length })}
            density="compact"
            horizontalOptions={{ minimumStepWidth: 112, collapsedVariant: 'withLabel' }}
          >
            {MAIN_STEPS.map((s, i) => (
              <Step key={s.path} step={i} label={t(s.i18nKey)} />
            ))}
          </Stepper>
        )}
      </header>

      <main
        id="setup-main"
        className={
          'mx-auto flex w-full max-w-xl flex-1 flex-col px-5 pb-16 pt-10 sm:max-w-2xl sm:px-8 ' +
          (isTopAlignedStep ? 'justify-start' : 'justify-center sm:pb-24')
        }
      >
        <div key={location.pathname} className="w-full animate-setup-slide-in">
          <Outlet />
        </div>
      </main>
    </div>
  )
}
