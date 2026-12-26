import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowRight } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Code } from '@astryxdesign/core/Code'
import { CodeBlock } from '@astryxdesign/core/CodeBlock'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { Link } from '@astryxdesign/core/Link'
import { Text } from '@astryxdesign/core/Text'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { useInstanceStatus } from '@/features/admin/hooks'
import type { InstanceStatusIssue } from '@/features/admin/api'
import { useTelemetryConsentPrompt } from '@/features/telemetry/hooks'
import { selectIsAdvancedMode, selectQuietDemo, useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'
import { instanceStatusFingerprint } from './instance-status'

/** A connector the operator declared: its fix is in its own container, not in Picsou's images. */
const DECLARED: Partial<Record<InstanceStatusIssue['code'], string>> = {
  CONNECTOR_UNREACHABLE: 'admin.instanceStatus.connectorUnreachable',
  CONNECTOR_UNAUTHORIZED: 'admin.instanceStatus.connectorUnauthorized',
  CONNECTOR_INCOMPATIBLE: 'admin.instanceStatus.connectorIncompatible',
  CONNECTOR_MANIFEST_INVALID: 'admin.instanceStatus.connectorManifestInvalid',
}

function explanationKey(issue: InstanceStatusIssue): string {
  const declared = DECLARED[issue.code]
  if (declared) return declared
  if (issue.code === 'SIDECAR_OUTDATED') return 'admin.instanceStatus.outdated'
  if (issue.expectedBase != null) return 'admin.instanceStatus.unreachableWithBase'
  return 'admin.instanceStatus.unreachable'
}

function Issues({ issues }: { issues: InstanceStatusIssue[] }) {
  const { t } = useTranslation()
  return (
    <ul className="flex flex-col gap-3">
      {issues.map((issue) => (
        <li key={`${issue.code}:${issue.sidecar}`} className="flex flex-col gap-0.5">
          {/* A declared connector is called as its members know it, once a connection kept its name. */}
          <Text weight="semibold">{issue.name ?? issue.sidecar}</Text>
          <Text type="supporting" color="secondary">{t(explanationKey(issue))}</Text>
          {issue.expectedBase != null && (
            <Text type="supporting" color="secondary">
              {t('admin.instanceStatus.expectedBase')}{' '}
              <Code>{issue.expectedBase}</Code>
            </Text>
          )}
        </li>
      ))}
    </ul>
  )
}

/**
 * Admin-only alert when a sidecar the household uses is unreachable or still on a pre-base image,
 * or when a newer Picsou release exists. Disabled on Desktop (which has its own Tauri updater and
 * native/WebView connectors). Dismiss persists a fingerprint; the dialog returns only when that
 * fingerprint changes. A clean status clears it, so the same problem coming back alerts again.
 * Stays closed while the telemetry consent dialog is on screen.
 */
export function InstanceStatusDialog() {
  const { t } = useTranslation()
  const isAdmin = useAuthStore((s) => s.user?.role === 'ADMIN')
  const quietDemo = useAppStore(selectQuietDemo)
  const desktopMode = useAppStore((s) => s.desktopMode)
  const isAdvancedMode = useAppStore(selectIsAdvancedMode)
  const dismissedFingerprint = useAppStore((s) => s.dismissedInstanceStatusFingerprint)
  const dismiss = useAppStore((s) => s.setDismissedInstanceStatusFingerprint)
  // Docker Compose sidecar diagnostics and manual release banners do not apply on Picsou Desktop
  // (where connectors run natively/bundled and Tauri handles app updates).
  const enabled = isAdmin && !quietDemo && !desktopMode && isAdvancedMode
  const { data: status } = useInstanceStatus(enabled)
  const telemetryConsent = useTelemetryConsentPrompt()

  const fingerprint = status ? instanceStatusFingerprint(status) : null
  const hasAlert = (status?.issues.length ?? 0) > 0 || status?.update != null
  const open =
    enabled &&
    !telemetryConsent.isLoading &&
    !telemetryConsent.open &&
    hasAlert &&
    fingerprint != null &&
    fingerprint !== dismissedFingerprint

  const clean = status != null && !hasAlert
  useEffect(() => {
    if (clean && dismissedFingerprint != null) dismiss(null)
  }, [clean, dismissedFingerprint, dismiss])

  function remember() {
    if (fingerprint) dismiss(fingerprint)
  }

  const issues = status?.issues ?? []
  const isDeclared = (issue: InstanceStatusIssue) => issue.code in DECLARED
  // Two sections: pulling Picsou's images fixes a built-in service, not a container of the operator's own.
  const declared = issues.filter(isDeclared)
  const builtIn = issues.filter((issue) => !isDeclared(issue))
  // With nothing else to report, the alert says what it is about: a declared connector is not
  // "misconfigured", and no release is waiting.
  const connectorsOnly = declared.length > 0 && builtIn.length === 0 && !status?.update

  return (
    // "info": the alert explains and asks nothing; Escape, the close button and « Plus tard » all
    // remember the fingerprint, so the same state does not come back on the next page.
    <Dialog isOpen={open} onOpenChange={(next) => { if (!next) remember() }} width={560} padding={6} purpose="info">
      {open && status && (
        <DialogLayout
          title={t('admin.instanceStatus.title')}
          subtitle={t(connectorsOnly ? 'admin.instanceStatus.connectorsDescription' : 'admin.instanceStatus.description')}
          onClose={remember}
          footer={
            <DialogActions>
              <Button label={t('admin.instanceStatus.later')} variant="primary" onClick={remember} className="picsou-touch-hit" />
            </DialogActions>
          }
        >
          {builtIn.length > 0 && (
            <section aria-labelledby="instance-issues" className="flex flex-col gap-3">
              <Heading level={3} id="instance-issues">{t('admin.instanceStatus.issuesTitle')}</Heading>
              <Issues issues={builtIn} />
              <Text type="supporting" color="secondary">{t('admin.instanceStatus.fixIntro')}</Text>
              <Commands lines={['docker compose pull', 'docker compose up -d']} />
              <Text type="supporting" color="secondary">{t('admin.instanceStatus.fixBuildIntro')}</Text>
              <Commands lines={['docker compose up -d --build']} />
            </section>
          )}

          {declared.length > 0 && (
            <section aria-labelledby="instance-connectors" className="flex flex-col gap-3">
              <Heading level={3} id="instance-connectors">{t('admin.instanceStatus.connectorsIssuesTitle')}</Heading>
              <Issues issues={declared} />
            </section>
          )}

          {status.update && (
            <section aria-labelledby="instance-update" className="flex flex-col gap-1.5">
              <Heading level={3} id="instance-update">{t('admin.instanceStatus.updateTitle')}</Heading>
              {/* The two versions with an arrow icon between them, not a typed glyph. */}
              <span className="inline-flex items-center gap-2">
                <Text hasTabularNumbers>{status.currentVersion}</Text>
                <Icon icon={ArrowRight} size="sm" color="secondary" aria-hidden />
                <Text weight="semibold" hasTabularNumbers>{status.update.latestVersion}</Text>
              </span>
              <Link href={status.update.releaseUrl} isExternalLink type="supporting">
                {t('admin.instanceStatus.releaseNotes')}
              </Link>
            </section>
          )}
        </DialogLayout>
      )}
    </Dialog>
  )
}

/** Commands to copy, one per line; plain text, since syntax colours would add hues the palette keeps off chrome. */
function Commands({ lines }: { lines: string[] }) {
  return (
    <CodeBlock code={lines.join('\n')} language="plaintext" hasLanguageLabel={false} size="sm" width="100%" isWrapped />
  )
}
