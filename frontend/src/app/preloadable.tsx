import { useEffect, useState, type ComponentType } from 'react'
import { RouteFallback } from '@/components/shared/RouteFallback'
import { clearChunkReloadMarker, retryChunkError } from '@/lib/chunk-reload'

type PageModule = { default: ComponentType }

// A resolved import still makes React.lazy suspend on first render. A route
// can instead mount a warm module immediately and reveal a cold one as soon
// as it arrives, without waiting for React's Suspense fallback delay.
export function lazy(load: () => Promise<PageModule>) {
  let ready: PageModule | null = null
  let pending: Promise<PageModule> | undefined

  function preload() {
    // Share code only. Queries and page state still belong to each guarded mount.
    pending ??= load().then(
      (mod) => {
        ready = mod
        return mod
      },
      (error) => {
        pending = undefined
        throw error
      },
    )
    return pending
  }

  function Page() {
    const [result, setResult] = useState<PageModule | { error: unknown } | null>(() => ready)

    useEffect(() => {
      if (result) {
        clearChunkReloadMarker()
        return
      }

      // An abandoned navigation can warm the module, but must never mount
      // its page or handle its rejection on behalf of a different route.
      let current = true
      void preload().then(
        (mod) => { if (current) setResult(mod) },
        (error) => {
          if (current && !retryChunkError(error)) setResult({ error })
        },
      )
      return () => { current = false }
    }, [result])

    if (!result) return <RouteFallback />
    if ('error' in result) throw result.error
    const Component = result.default
    return <Component />
  }

  Page.preload = preload
  return Page
}
