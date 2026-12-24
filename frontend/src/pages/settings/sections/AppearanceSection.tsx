import { useEffect, useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import { SUPPORTED_LOCALES, resolveLocale } from '@/i18n/locales'
import { isChristmasSeason } from '@/lib/christmas'
import { type Theme, applyTheme, getStoredTheme } from '@/lib/theme'
import { formatDate, getLocale } from '@/lib/utils'
import { useAppStore, type DateFormat } from '@/stores/app-store'

/**
 * One choice of the card: its name, then its options. Side by side once the card has room, so a
 * wide card reads as a list of settings rather than controls stretched across it; stacked on a
 * phone.
 */
function Choice({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-2 py-4 first:pt-0 last:pb-0 @[34rem]:flex-row @[34rem]:items-center @[34rem]:justify-between @[34rem]:gap-6">
      <div className="flex min-w-0 flex-col gap-0.5">
        {/* Shown for sight; the control carries the same words as its name. */}
        <Text weight="medium" aria-hidden>{label}</Text>
        {hint && <Text type="supporting" color="secondary" hasTabularNumbers>{hint}</Text>}
      </div>
      <div className="w-full shrink-0 @[34rem]:w-80">{children}</div>
    </div>
  )
}

/**
 * How Picsou looks: the theme, the language and how dates are written, each applied as it is
 * picked. Hiding the amounts left this section for the eye in the frame, reachable from every page.
 */
export function AppearanceSection() {
  const { t, i18n } = useTranslation()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const advancedMode = useAppStore((s) => s.advancedMode)
  const setAdvancedMode = useAppStore((s) => s.setAdvancedMode)
  const dateFormat = useAppStore((s) => s.dateFormat)
  const setDateFormat = useAppStore((s) => s.setDateFormat)
  const christmasMode = useAppStore((s) => s.christmasMode)
  const setChristmasMode = useAppStore((s) => s.setChristmasMode)
  const advancedHintId = useId()
  const christmasHintId = useId()

  const [theme, setTheme] = useState<Theme>(getStoredTheme)
  useEffect(() => {
    applyTheme(theme)
  }, [theme])

  // i18next persists the choice itself (localStorage key "picsou-locale"); the state only keeps
  // the control on the language just picked while the translations load.
  const [locale, setLocale] = useState(i18n.language)
  const changeLocale = (code: string) => {
    void i18n.changeLanguage(code)
    setLocale(code)
  }

  // Today's date in the format chosen, which says more than the format's name.
  const sampleDate = formatDate(new Date().toLocaleDateString('en-CA'), getLocale())

  return (
    <div className="flex flex-col gap-6">
      <Card padding={5}>
        <div className="@container divide-y divide-border">
          <Choice label={t('settings.theme')}>
            <SegmentedControl label={t('settings.theme')} value={theme} onChange={(v) => setTheme(v as Theme)} layout="fill">
              <SegmentedControlItem value="light" label={t('settings.themeLight')} />
              <SegmentedControlItem value="dark" label={t('settings.themeDark')} />
              <SegmentedControlItem value="system" label={t('settings.themeSystem')} />
            </SegmentedControl>
          </Choice>
          <Choice label={t('settings.language')}>
            <SegmentedControl label={t('settings.language')} value={resolveLocale(locale).code} onChange={changeLocale} layout="fill">
              {SUPPORTED_LOCALES.map((l) => (
                <SegmentedControlItem key={l.code} value={l.code} label={l.label} />
              ))}
            </SegmentedControl>
          </Choice>
          <Choice label={t('settings.dateFormat')} hint={sampleDate}>
            <SegmentedControl label={t('settings.dateFormat')} value={dateFormat} onChange={(v) => setDateFormat(v as DateFormat)} layout="fill">
              <SegmentedControlItem value="locale" label={t('settings.dateFormatLocale')} />
              <SegmentedControlItem value="iso" label={t('settings.dateFormatIso')} />
            </SegmentedControl>
          </Choice>
        </div>
      </Card>

      {/* Out of season the mode shows nothing, so neither does its switch. */}
      {isChristmasSeason(new Date()) && (
        <Card padding={5}>
          <div className="flex items-start justify-between gap-4">
            <div className="flex min-w-0 flex-col gap-1">
              <Text weight="medium">{t('christmas.mode')}</Text>
              <Text id={christmasHintId} type="supporting" color="secondary">{t('christmas.modeHint')}</Text>
            </div>
            <Switch
              label={t('christmas.mode')}
              isLabelHidden
              aria-describedby={christmasHintId}
              value={christmasMode !== 'off'}
              onChange={(on) => setChristmasMode(on ? 'snowing' : 'off')}
            />
          </div>
        </Card>
      )}

      {desktopMode && (
        <Card padding={5}>
          <div className="flex items-start justify-between gap-4">
            <div className="flex min-w-0 flex-col gap-1">
              <Text weight="medium">{t('desktop.advancedMode.title')}</Text>
              <Text id={advancedHintId} type="supporting" color="secondary">{t('desktop.advancedMode.description')}</Text>
            </div>
            <Switch
              label={t('desktop.advancedMode.title')}
              isLabelHidden
              aria-describedby={advancedHintId}
              value={advancedMode}
              onChange={setAdvancedMode}
            />
          </div>
        </Card>
      )}
    </div>
  )
}
