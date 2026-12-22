export type Theme = 'light' | 'dark' | 'system'

export function getStoredTheme(): Theme {
  return (localStorage.getItem('theme') as Theme) ?? 'system'
}

export function applyTheme(theme: Theme) {
  const root = document.documentElement
  const dark = theme === 'dark' || (theme === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches)
  root.classList.toggle('dark', dark)
  // Astryx reads the mode from `data-theme` on <html>: its reset gives a root without one
  // `color-scheme: light dark`, which draws native controls dark on a light page under a dark
  // OS. The root Theme (app/providers.tsx) writes it too once React renders; public/theme-init.js
  // writes it before the first paint.
  const mode = dark ? 'dark' : 'light'
  root.dataset.theme = mode
  // The browser's bars take the colour of the theme in use, not of the system's.
  for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) {
    meta.setAttribute('media', meta.dataset.scheme === mode ? 'all' : 'not all')
  }
  localStorage.setItem('theme', theme)
}

export function initSystemThemeListener() {
  window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
    if (getStoredTheme() === 'system') applyTheme('system')
  })
}
