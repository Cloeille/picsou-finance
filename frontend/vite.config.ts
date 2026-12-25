import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import basicSsl from '@vitejs/plugin-basic-ssl'
import path from 'path'
import fs from 'node:fs'

const localCertPath = path.resolve(import.meta.dirname, '.local/certs/picsou-local-cert.pem')
const localKeyPath = path.resolve(import.meta.dirname, '.local/certs/picsou-local-key.pem')

interface PackageJson {
  version: string
}

const packageJsonPath = path.resolve(import.meta.dirname, 'package.json')
const packageJson = JSON.parse(fs.readFileSync(packageJsonPath, 'utf8')) as PackageJson
const appVersion = process.env.VITE_APP_VERSION ?? packageJson.version

export default defineConfig(({ command }) => {
  const hasLocalCerts =
    command === 'serve' && fs.existsSync(localCertPath) && fs.existsSync(localKeyPath)
  // Dev server TLS is a local-convenience choice (self-signed cert, browser
  // warning dance). VITE_DISABLE_HTTPS=true serves plain HTTP instead --
  // same pattern as the PORT override above, and what the dev profile
  // expects (secure-cookies=false, http:// CORS origins).
  const disableHttps = process.env.VITE_DISABLE_HTTPS === 'true'
  const localHttps = hasLocalCerts && !disableHttps
    ? {
        cert: fs.readFileSync(localCertPath),
        key: fs.readFileSync(localKeyPath),
      }
    : undefined

  return {
    define: {
      __APP_VERSION__: JSON.stringify(appVersion),
    },
    plugins: [
      react(),
      tailwindcss(),
      ...(command === 'serve' && !hasLocalCerts && !disableHttps ? [basicSsl()] : []),
    ],
    resolve: {
      alias: {
        '@': path.resolve(import.meta.dirname, './src'),
      },
      // Force a single React instance. Without this a transitive dep can resolve
      // its own copy, which surfaces as "dispatcher is null" / "can't access
      // useContext" at runtime (two Reacts → hooks talk to the wrong renderer).
      dedupe: ['react', 'react-dom'],
    },
    optimizeDeps: {
      // Pre-bundle the whole runtime dependency surface on first start. Routes are
      // lazy-loaded, so navigating used to let Vite discover a new dep mid-session,
      // re-optimize, and soft-reload — leaving react and react-dom on mismatched
      // optimize-deps hashes (two React instances → "dispatcher is null"). Listing
      // everything up front makes the first crawl comprehensive and avoids the
      // mid-session re-optimization that triggered the crash.
      include: [
        'react',
        'react-dom',
        'react-dom/client',
        'react/jsx-runtime',
        'react-router',
        'react-i18next',
        'i18next',
        'i18next-browser-languagedetector',
        '@tanstack/react-query',
        'react-hook-form',
        '@hookform/resolvers/zod',
        'axios',
        'zod',
        'zustand',
        'recharts',
        '@phosphor-icons/react',
        'sonner',
        'class-variance-authority',
        'clsx',
        'tailwind-merge',
        'input-otp',
        '@novnc/novnc',
      ],
    },
    server: {
      // PORT override lets tooling (preview harnesses, parallel worktrees) pick
      // a free port; defaults to the documented 5173.
      port: Number(process.env.PORT) || 5173,
      https: localHttps,
      proxy: {
        '/api': {
          target: process.env.VITE_API_TARGET || 'http://localhost:8080',
          changeOrigin: true,
          // Dev only: the IdP post-logout URL names the Vite origin, as /oauth2 does below.
          xfwd: true,
          // The remote browsers (AMEX, E*TRADE) relay VNC over /api/<bank>/webview/view/{id}.
          ws: true,
          // http-proxy sets x-forwarded-host for REST but not on the WebSocket upgrade, so
          // the remote-view same-origin check sees the backend host instead of Vite's.
          configure: (proxy) => {
            proxy.on('proxyReqWs', (proxyReq, req) => {
              if (req.headers.host) proxyReq.setHeader('x-forwarded-host', req.headers.host)
            })
          },
        },
        '/actuator': {
          target: process.env.VITE_API_TARGET || 'http://localhost:8080',
          changeOrigin: true,
        },
        // SSO chain endpoints (start/callback POSTs + the authorization-server
        // authorize/consent flow). xfwd lets the backend build the dev redirect_uri on
        // the Vite origin: it applies the forwarded origin
        // from any peer, and the client address only comes from PICSOU_PROXY_IP.
        '/oauth2': {
          target: process.env.VITE_API_TARGET || 'http://localhost:8080',
          changeOrigin: true,
          xfwd: true,
        },
        // Embedded MCP server (HTTP+SSE): GET /mcp stream + POST /mcp/message.
        // http-proxy streams Server-Sent Events as-is, so an MCP client can point
        // at the dev origin (:5173) instead of reaching the backend directly.
        '/mcp': {
          target: process.env.VITE_API_TARGET || 'http://localhost:8080',
          changeOrigin: true,
        },
      },
    },
    build: {
      outDir: 'dist',
      sourcemap: false,
      // A small font subset inlined as a data: URI is refused by the backend's
      // Content-Security-Policy (font-src 'self') and logs an error on every page.
      assetsInlineLimit: (filePath) => (/\.woff2?$/.test(filePath) ? false : undefined),
      rolldownOptions: {
        output: {
          codeSplitting: {
            // Every module the entry imports statically goes into one file. The default gives each
            // set of routes sharing a module its own chunk: about 145 small files, all needed
            // before the first paint, that a browser fetches six at a time over HTTP/1.1. Lazy
            // routes keep their own chunks. A second group for the libraries saves nothing after
            // an update: tree shaking changes that file whenever the app uses one more icon or
            // component. Never cut a group with `maxSize`: its pieces import each other and the
            // page crashes at startup (e2e-build/ checks that it does not).
            groups: [{ name: 'initial', tags: ['$initial'] }],
          },
        },
      },
    },
  }
})
