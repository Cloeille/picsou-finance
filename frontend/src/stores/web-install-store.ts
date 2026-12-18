import { create } from 'zustand'

// Chromium can offer installation before the lazy Settings route has even loaded.
// The one-shot event belongs to this document and cannot survive a reload.
interface InstallPrompt extends Event {
  prompt(): Promise<{ outcome: 'accepted' | 'dismissed' }>
}

type Offer = 'manual' | 'prompting' | 'dismissed' | 'installed' | InstallPrompt
export const useWebInstallStore = create<{ offer: Offer }>(() => ({ offer: 'manual' }))

export function watchWebInstall() {
  const standalone = window.matchMedia('(display-mode: standalone), (display-mode: window-controls-overlay)')
  const ios = navigator as Navigator & { standalone?: boolean }
  const installed = () => useWebInstallStore.setState({ offer: 'installed' })
  const onPrompt = (event: Event) => {
    const offer = event as InstallPrompt
    if (typeof offer.prompt !== 'function' || standalone.matches || ios.standalone) return
    event.preventDefault()
    // Chromium can immediately re-offer after cancellation, even before prompt() resolves.
    // Keep the manual steps reachable for the rest of this page visit.
    const current = useWebInstallStore.getState().offer
    if (current === 'prompting' || current === 'dismissed') return
    useWebInstallStore.setState({ offer })
  }
  const onDisplayChange = () => {
    if (standalone.matches || ios.standalone) installed()
  }

  onDisplayChange()
  standalone.addEventListener('change', onDisplayChange)
  window.addEventListener('beforeinstallprompt', onPrompt)
  window.addEventListener('appinstalled', installed)
  return () => {
    standalone.removeEventListener('change', onDisplayChange)
    window.removeEventListener('beforeinstallprompt', onPrompt)
    window.removeEventListener('appinstalled', installed)
  }
}

export async function requestWebInstall() {
  const { getState, setState } = useWebInstallStore
  const { offer } = getState()
  if (offer === 'dismissed') return 'manual'
  if (typeof offer === 'string') return offer

  // Consume before calling prompt() to prevent a double click from reusing the event.
  setState({ offer: 'prompting' })
  try {
    const { outcome } = await offer.prompt()
    // A concurrent appinstalled event takes precedence over the prompt's result.
    if (getState().offer === 'prompting') {
      setState({ offer: outcome === 'accepted' ? 'installed' : 'dismissed' })
    }
    return outcome
  } catch {
    // An expired prompt still leaves the browser's own install menu available.
    if (getState().offer === 'prompting') setState({ offer: 'manual' })
    return 'manual'
  }
}
