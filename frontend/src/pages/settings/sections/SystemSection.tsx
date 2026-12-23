import { useEffect, useId } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Badge } from '@astryxdesign/core/Badge'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Switch } from '@astryxdesign/core/Switch'
import { ArrowSquareOut, ArrowsClockwise, CaretRight, UsersThree } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { useInstanceStatus } from '@/features/admin/hooks'
import { APP_VERSION } from '@/lib/app-version'
import { PICSOU_GITHUB_URL } from '@/lib/whats-new-latest'
import { selectQuietDemo, useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import { useDesktopUpdateBridge, useDesktopUpdateStore } from '@/stores/desktop-update-store'
import { DataExportCard } from './DataExportCard'
import { DeletedAccountsSection } from './DeletedAccountsSection'

const GITHUB_REPOSITORY = PICSOU_GITHUB_URL.replace('https://github.com/', '')

/**
 * The household and the instance: who shares this Picsou, the accounts deleted and still
 * restorable, what can be exported, and the version under way with its updates.
 */
export function SystemSection() {
  const { t } = useTranslation()

  return (
    <div className="flex flex-col gap-6">
      {/* The card is the link: its one row fills it, corners included, as the list of sections
          does. Inside the card's padding, its hover band left more room above than beside it. */}
      <Card padding={0}>
        <List edge="bleed" density="spacious">
          <ListItem
            startContent={<Icon icon={UsersThree} />}
            label={<span>{t('settings.family')}</span>}
            description={<span>{t('settings.familyDescription')}</span>}
            endContent={<Icon icon={CaretRight} color="secondary" />}
            href="/settings/family"
          />
        </List>
      </Card>

      <Card padding={5}>
        <CardHeader title={t('settings.deletedAccounts.title')} help={t('settings.deletedAccounts.description')} />
        <DeletedAccountsSection />
      </Card>

      <DataExportCard />

      <AboutCard />
    </div>
  )
}

function AboutCard() {
  const { t } = useTranslation()
  const quietDemo = useAppStore(selectQuietDemo)
  const desktopMode = useAppStore((s) => s.desktopMode)
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  useDesktopUpdateBridge()
  const desktop = useDesktopUpdateStore()
  const nightlyHintId = useId()
  const { enabled: desktopUpdates, loadNightly } = desktop
  useEffect(() => {
    if (desktopUpdates) void loadNightly()
  }, [desktopUpdates, loadNightly])
  // The desktop app updates itself; on the web an administrator is told when the server has a
  // newer release, since only they can install it.
  const webUpdates = isAdmin && !quietDemo && !desktopMode && !desktop.enabled
  const instance = useInstanceStatus(webUpdates)
  const version = desktop.currentVersion || instance.data?.currentVersion || APP_VERSION

  const available = desktop.enabled ? desktop.availableVersion : (instance.data?.update?.latestVersion ?? null)
  const upToDate = desktop.enabled
    ? desktop.checked && !desktop.checking && !desktop.error && !desktop.availableVersion
    : webUpdates && instance.data != null && available == null
  const checking = desktop.enabled ? desktop.checking : instance.isFetching

  return (
    <Card padding={5}>
      <CardHeader title={t('settings.about')} />
      {/* The card's last row unless an update check failed, whose message then closes it. */}
      <List
        edge="outset"
        hasDividers
        className={desktop.enabled && desktop.error ? undefined : 'picsou-list-ends-card'}
      >
        <ListItem
          label={<span>{t('settings.version')}</span>}
          description={
            <span className="flex flex-wrap items-center gap-2">
              <span className="tabular-nums">Picsou v{version}</span>
              {available && <Badge variant="success" label={t('whatsNew.updateAvailable', { version: `v${available}` })} />}
              {upToDate && <Badge variant="success" label={t('whatsNew.upToDate')} />}
            </span>
          }
          endContent={
            desktop.enabled || webUpdates ? (
              <div className="flex shrink-0 flex-wrap items-center justify-end gap-2">
                {desktop.enabled && desktop.availableVersion && (
                  <Button
                    label={desktop.installing ? t('desktop.update.installing') : t('desktop.update.install')}
                    variant="primary"
                    size="sm"
                    isLoading={desktop.installing}
                    isDisabled={desktop.checking}
                    onClick={() => void desktop.installUpdate()}
                  />
                )}
                <Button
                  label={checking && desktop.enabled ? t('desktop.update.checking') : t('whatsNew.checkUpdates')}
                  icon={<Icon icon={ArrowsClockwise} />}
                  variant="secondary"
                  size="sm"
                  isLoading={checking}
                  isDisabled={desktop.installing}
                  onClick={() => void (desktop.enabled ? desktop.checkForUpdates() : instance.refetch())}
                />
              </div>
            ) : undefined
          }
        />
        {desktop.enabled && desktop.nightly !== null && (
          <ListItem
            label={<span>{t('desktop.update.nightly')}</span>}
            description={<span id={nightlyHintId}>{t('desktop.update.nightlyHint')}</span>}
            endContent={
              <Switch
                label={t('desktop.update.nightly')}
                isLabelHidden
                aria-describedby={nightlyHintId}
                value={desktop.nightly}
                isDisabled={desktop.checking || desktop.installing}
                onChange={(nightly: boolean) =>
                  void desktop.setNightly(nightly).then((saved) => {
                    if (!saved) toast.error(t('desktop.update.nightlyNotSaved'))
                  })
                }
              />
            }
          />
        )}
        <ListItem
          label={<span>{t('settings.sourceCode')}</span>}
          description={<span>{GITHUB_REPOSITORY}</span>}
          endContent={<Icon icon={ArrowSquareOut} color="secondary" />}
          href={PICSOU_GITHUB_URL}
          target="_blank"
          rel="noreferrer"
        />
        <ListItem
          label={<span>{t('settings.contributors.link')}</span>}
          endContent={<Icon icon={CaretRight} color="secondary" />}
          href="/settings/contributors"
        />
      </List>
      {desktop.enabled && desktop.error && (
        <div className="pt-3">
          {/* Announced: it answers the check the member just asked for. */}
          <Banner status="error" title={t('desktop.update.checkFailed')} role="alert" />
        </div>
      )}
    </Card>
  )
}
