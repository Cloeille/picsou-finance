import { create } from 'zustand'
import { persist } from 'zustand/middleware'

export type DateFormat = 'locale' | 'iso'

/** What the member keeps of the Christmas mode: everything, the decor without the falling snow, or nothing. */
export type ChristmasMode = 'snowing' | 'still' | 'off'

interface AppState {
  sidebarCollapsed: boolean
  demoMode: boolean
  /**
   * The demo answers as an instance with every option on and a few things failing
   * (`VITE_DEMO_EVERYTHING`, see `demo/everything.ts`), for a design review. Runtime only.
   */
  demoEverything: boolean
  /** True when the backend runs inside the local Desktop app (APP_DESKTOP_MODE=true). Runtime only. */
  desktopMode: boolean
  /** True when Desktop password lock is enabled on the backend. Runtime only. */
  desktopLockEnabled: boolean
  /** True when Desktop detected an untouched legacy postgres/ folder alongside a fresh SQLite DB. Runtime only. */
  legacyPostgresDetected: boolean
  /** ISO 4217 code every converted total is expressed in, from `GET /api/setup/status`. Runtime only. */
  referenceCurrency: string
  /**
   * Reveals server/developer controls in Desktop Mode (Admin, MCP keys, OAuth apps, raw debug logs).
   * Persisted in localStorage; ignored outside Desktop Mode where all controls are always visible.
   */
  advancedMode: boolean
  dateFormat: DateFormat
  dismissedInstanceStatusFingerprint: string | null
  /** Desktop update version dismissed from the top banner. Reappears only for a newer version. */
  dismissedDesktopUpdateVersion: string | null
  /** The telemetry consent dialog was closed unanswered. Page-load only, never persisted. */
  telemetryConsentDismissed: boolean
  /**
   * Privacy mode: every amount on screen is replaced by a fixed-length mask, chart scales
   * included, so Picsou can be demoed without disclosing what it is worth.
   */
  hideAmounts: boolean
  /** Local custom profile photos keyed by memberId (or "self"), stored as compact 192px data URLs. */
  profilePhotos: Record<string, string>
  /**
   * Release whose card the user closed. The card stays hidden for that version only and comes
   * back with the next release.
   */
  dismissedWhatsNewVersion: string | null
  /** The Christmas decor, on by default. No date takes it down: a release will. */
  christmasMode: ChristmasMode
  toggleSidebar: () => void
  setDemoMode: (enabled: boolean) => void
  setDesktopStatus: (desktopMode: boolean, desktopLockEnabled: boolean, legacyPostgresDetected?: boolean) => void
  setDesktopLockEnabled: (enabled: boolean) => void
  setReferenceCurrency: (currency: string) => void
  setAdvancedMode: (enabled: boolean) => void
  setDateFormat: (format: DateFormat) => void
  setDismissedInstanceStatusFingerprint: (fingerprint: string | null) => void
  setDismissedDesktopUpdateVersion: (version: string | null) => void
  dismissTelemetryConsent: () => void
  toggleHideAmounts: () => void
  setHideAmounts: (hidden: boolean) => void
  setProfilePhoto: (key: string, dataUrl: string | null) => void
  dismissWhatsNew: (version: string) => void
  setChristmasMode: (mode: ChristmasMode) => void
}

/**
 * The published demo: it serves no administrator alert, update or connector report, so the
 * screens that show them stay closed. The everything-on demo serves them, and shows them.
 */
export function selectQuietDemo(state: Pick<AppState, 'demoMode' | 'demoEverything'>): boolean {
  return state.demoMode && !state.demoEverything
}

/**
 * Effective advanced mode: always true on Web/Docker (!desktopMode),
 * opt-in via Settings on Desktop Mode.
 */
export function selectIsAdvancedMode(
  state: Pick<AppState, 'desktopMode' | 'advancedMode'>,
): boolean {
  return !state.desktopMode || Boolean(state.advancedMode)
}

export const useAppStore = create<AppState>()(
  persist(
    (set) => ({
      sidebarCollapsed: false,
      demoMode: import.meta.env.VITE_DEMO_MODE === 'true',
      demoEverything: import.meta.env.VITE_DEMO_MODE === 'true' && import.meta.env.VITE_DEMO_EVERYTHING === 'true',
      desktopMode: false,
      desktopLockEnabled: false,
      legacyPostgresDetected: false,
      referenceCurrency: 'EUR',
      advancedMode: false,
      dateFormat: 'locale',
      dismissedInstanceStatusFingerprint: null,
      dismissedDesktopUpdateVersion: null,
      telemetryConsentDismissed: false,
      hideAmounts: false,
      profilePhotos: {},
      dismissedWhatsNewVersion: null,
      christmasMode: 'snowing',
      toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),
      setDemoMode: (enabled) => set({ demoMode: enabled }),
      setDesktopStatus: (desktopMode, desktopLockEnabled, legacyPostgresDetected) =>
        set((s) => ({
          desktopMode,
          desktopLockEnabled,
          legacyPostgresDetected: legacyPostgresDetected ?? s.legacyPostgresDetected,
        })),
      setDesktopLockEnabled: (desktopLockEnabled) => set({ desktopLockEnabled }),
      setReferenceCurrency: (referenceCurrency) => set({ referenceCurrency }),
      setAdvancedMode: (advancedMode) => set({ advancedMode }),
      setDateFormat: (format) => set({ dateFormat: format }),
      setDismissedInstanceStatusFingerprint: (fingerprint) =>
        set({ dismissedInstanceStatusFingerprint: fingerprint }),
      setDismissedDesktopUpdateVersion: (version) =>
        set({ dismissedDesktopUpdateVersion: version }),
      dismissTelemetryConsent: () => set({ telemetryConsentDismissed: true }),
      toggleHideAmounts: () => set((s) => ({ hideAmounts: !s.hideAmounts })),
      setHideAmounts: (hidden) => set({ hideAmounts: hidden }),
      setProfilePhoto: (key, dataUrl) =>
        set((s) => {
          const next = { ...s.profilePhotos }
          if (dataUrl) next[key] = dataUrl
          else delete next[key]
          return { profilePhotos: next }
        }),
      dismissWhatsNew: (version) => set({ dismissedWhatsNewVersion: version }),
      setChristmasMode: (christmasMode) => set({ christmasMode }),
    }),
    {
      name: 'picsou-app',
      partialize: (s) => ({
        sidebarCollapsed: s.sidebarCollapsed,
        advancedMode: s.advancedMode,
        dateFormat: s.dateFormat,
        dismissedInstanceStatusFingerprint: s.dismissedInstanceStatusFingerprint,
        dismissedDesktopUpdateVersion: s.dismissedDesktopUpdateVersion,
        // An allowlist: a field left out here is silently not persisted -- no type error, no
        // runtime error, the setting simply does not survive a reload. Mid-demo, that would be
        // a refresh away from showing everything.
        hideAmounts: s.hideAmounts,
        profilePhotos: s.profilePhotos,
        dismissedWhatsNewVersion: s.dismissedWhatsNewVersion,
        christmasMode: s.christmasMode,
      }),
    }
  )
)
