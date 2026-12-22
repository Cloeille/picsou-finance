// First import: index.css names the cascade layers, and the page ranks a layer where it first
// sees its name. A module imported above it that brought its own stylesheet would rank first.
import './index.css'
import { i18nReady } from './i18n'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { RouterProvider } from 'react-router/dom'
import { Providers } from './app/providers'
import { startBootPrefetch } from './app/boot-prefetch'
import { router } from './app/routes'
import { createQueryClient } from './lib/query-client'
import { initSystemThemeListener, applyTheme, getStoredTheme } from './lib/theme'
import { installChunkReloadListener } from './lib/chunk-reload'
import { watchWebInstall } from './stores/web-install-store'
import { ErrorBoundary } from './components/shared/ErrorBoundary'
import { ConnectionGuard } from './components/shared/ConnectionGuard'

installChunkReloadListener()
watchWebInstall()
initSystemThemeListener()
applyTheme(getStoredTheme())

const queryClient = createQueryClient()
startBootPrefetch(queryClient, window.location)

const root = document.getElementById('root')
if (!root) throw new Error('Root element not found')

// A non-default language arrives as its own chunk: render once it is there, so the first paint
// is never raw keys. The boot indicator in index.html covers the wait; the first render replaces
// it. i18next resolves even when the fetch fails, and then renders in French.
i18nReady.then(() =>
  createRoot(root).render(
    <StrictMode>
      <Providers queryClient={queryClient}>
        <ErrorBoundary>
          <ConnectionGuard>
            <RouterProvider router={router} />
          </ConnectionGuard>
        </ErrorBoundary>
      </Providers>
    </StrictMode>
  )
)
