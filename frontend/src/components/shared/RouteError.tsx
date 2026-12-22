import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { useRouteError } from 'react-router'
import { isChunkLoadError } from '@/lib/chunk-reload'
import { captureException } from '@/lib/telemetry'
import { CrashFallback } from './ErrorBoundary'

/**
 * The crash screen of a page. The router catches what a page throws before the root
 * `ErrorBoundary` can, and without this element it shows its own bare "Unexpected Application Error!".
 */
export function RouteError() {
  const { t } = useTranslation()
  const error = useRouteError()
  const missingChunk = isChunkLoadError(error)

  useEffect(() => {
    // A file that did not load is the connection or the browser, not a defect to report.
    if (!missingChunk) captureException(error)
  }, [error, missingChunk])

  return <CrashFallback description={missingChunk ? t('error.chunkDesc') : undefined} />
}
