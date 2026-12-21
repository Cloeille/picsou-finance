import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { CodeBlock } from '@astryxdesign/core/CodeBlock'
import { Dialog, DialogHeader } from '@astryxdesign/core/Dialog'
import { Icon } from '@astryxdesign/core/Icon'
import { Layout, LayoutContent, LayoutFooter } from '@astryxdesign/core/Layout'
import { Link } from '@astryxdesign/core/Link'
import { Text } from '@astryxdesign/core/Text'
import { useInstanceStatus } from '@/features/admin/hooks'
import { useAuthStore } from '@/stores/auth-store'
import { selectQuietDemo, useAppStore } from '@/stores/app-store'
import {
  PICSOU_RELEASES_URL,
  PICSOU_UPDATE_COMMAND,
  WHATS_NEW_RELEASES,
  releaseNotesUrl,
  resolveWhatsNewLocale,
} from '@/lib/whats-new'
import { formatDate, getLocale } from '@/lib/utils'

interface WhatsNewDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
}

export function WhatsNewDialog({ open, onOpenChange }: WhatsNewDialogProps) {
  const { t, i18n } = useTranslation()
  const locale = resolveWhatsNewLocale(i18n.resolvedLanguage ?? i18n.language)
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const quietDemo = useAppStore(selectQuietDemo)
  const desktopMode = useAppStore((s) => s.desktopMode)
  const { data: instanceStatus } = useInstanceStatus(open && isAdmin && !quietDemo)
  const update = instanceStatus?.update

  return (
    // Padding 6 (24 px): one step above the cards' 5, as a modal sits above them.
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={520} padding={6} purpose="info">
      {/* DialogHeader is a LayoutHeader: it carries its own inset and expects the body and the
          actions in the matching Layout slots. Content placed next to it directly starts at the
          dialog's edge while the title sits one inset further in. */}
      <Layout
        header={
          <DialogHeader
            title={t('whatsNew.title')}
            subtitle={t('whatsNew.subtitle')}
            onOpenChange={onOpenChange}
          />
        }
        content={
          <LayoutContent>
            <div className="flex flex-col gap-6">
              {update && (
                <div className="flex flex-col gap-2.5 rounded-[var(--radius-container)] border border-[var(--color-border)] bg-[var(--color-background-muted)] p-4">
                  <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                    <Text weight="semibold">
                      {t('whatsNew.updateAvailable', { version: `v${update.latestVersion}` })}
                    </Text>
                    <Link href={update.releaseUrl} isExternalLink type="supporting">
                      {t('whatsNew.viewReleaseNotes')}
                    </Link>
                  </div>
                  {/* The Docker command means nothing to Desktop, which updates itself. */}
                  {!desktopMode && (
                    <>
                      <Text type="supporting" color="secondary">{t('whatsNew.updateInstructions')}</Text>
                      {/* Plain text: syntax colours would add hues the palette keeps off chrome. */}
                      <CodeBlock
                        code={PICSOU_UPDATE_COMMAND}
                        language="plaintext"
                        hasLanguageLabel={false}
                        size="sm"
                        width="100%"
                        isWrapped
                      />
                    </>
                  )}
                </div>
              )}

              {WHATS_NEW_RELEASES.map((release) => (
                <section key={release.version} className="flex flex-col gap-2">
                  <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                    <span className="inline-flex items-baseline gap-2">
                      <Text as="h3" weight="semibold" hasTabularNumbers>{release.version}</Text>
                      <Text type="supporting" color="secondary" hasTabularNumbers>
                        {formatDate(release.date, getLocale())}
                      </Text>
                    </span>
                    <Link href={releaseNotesUrl(release.version)} isExternalLink type="supporting">
                      {t('whatsNew.seeMore')}
                    </Link>
                  </div>
                  <ul className="flex list-disc flex-col gap-1.5 pl-5 text-[var(--color-text-primary)] marker:text-[var(--color-icon-accent)]">
                    {release.highlights[locale].map((item) => (
                      <li key={item}>
                        <Text>{item}</Text>
                      </li>
                    ))}
                  </ul>
                </section>
              ))}
            </div>
          </LayoutContent>
        }
        footer={
          <LayoutFooter>
            {/* Side by side from 640 px; below, the two labels no longer fit one row, so they
                stack at full width with the primary action on top, under the thumb. The 12 px
                gap lets each 32 px button take a 44 px touch area without overlap. */}
            <div className="flex flex-col-reverse gap-3 sm:flex-row sm:justify-end [&>*]:w-full sm:[&>*]:w-auto">
              <Button
                label={t('whatsNew.fullChangelog')}
                variant="secondary"
                href={PICSOU_RELEASES_URL}
                target="_blank"
                rel="noreferrer"
                // Astryx's Icon, not a bare Phosphor glyph: it takes the button's icon size.
                endContent={<Icon icon="externalLink" />}
                className="picsou-touch-hit"
              />
              <Button
                label={t('common.close')}
                variant="primary"
                onClick={() => onOpenChange(false)}
                className="picsou-touch-hit"
              />
            </div>
          </LayoutFooter>
        }
      />
    </Dialog>
  )
}
