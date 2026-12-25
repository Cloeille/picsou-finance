import { useEffect } from 'react'
import { EmptyState } from '@astryxdesign/core/EmptyState'
import { Icon } from '@astryxdesign/core/Icon'
import { WarningCircle } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { useRouteError } from 'react-router'
import { isChunkLoadError } from '@/lib/chunk-reload'
import { captureException } from '@/lib/telemetry'
import { CrashFallback, ReloadButton } from './ErrorBoundary'

/**
 * The crash screen of a page. The router catches what a page throws before the root
 * `ErrorBoundary` can, and without this element it shows its own bare "Unexpected Application Error!".
 * `inApp`: the app shell stays around it, with its menu.
 */
export function RouteError({ inApp = false }: { inApp?: boolean }) {
  const { t } = useTranslation()
  const error = useRouteError()
  const missingChunk = isChunkLoadError(error)

  useEffect(() => {
    // A file that did not load is the connection or the browser, not a defect to report.
    if (!missingChunk) captureException(error)
  }, [error, missingChunk])

  const description = missingChunk ? t('error.chunkDesc') : t('error.crashDesc')
  if (!inApp) return <CrashFallback description={description} />
  return (
    <div className="flex flex-1 items-center justify-center p-2">
      <EmptyState
        icon={<Icon icon={WarningCircle} />}
        title={t('error.crashTitle')}
        headingLevel={1}
        description={description}
        actions={<ReloadButton />}
      />
    </div>
  )
}
