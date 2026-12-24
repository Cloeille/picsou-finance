import { defineConfig } from '@playwright/test'
import base from './playwright.config'

const outDir = 'node_modules/.e2e-build'
const url = 'http://localhost:4173'

// The production bundle in a browser. The main suite runs on the dev server, which serves modules one
// by one: a bundle whose chunks load in the wrong order builds without a warning and shows a blank page.
export default defineConfig({
  ...base,
  testDir: './e2e-build',
  use: { ...base.use, baseURL: url },
  webServer: {
    command: `bunx vite build --outDir ${outDir} --emptyOutDir && bunx vite preview --outDir ${outDir} --port 4173 --strictPort`,
    url,
    reuseExistingServer: false,
    timeout: 180_000,
    env: { ...process.env, VITE_DEMO_MODE: 'true', VITE_DISABLE_HTTPS: 'true' },
  },
})
