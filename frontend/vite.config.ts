// From VisualCI (Apache-2.0), changed: the app's page only (no landing page, docs or prerendering).
import { defineConfig, loadEnv } from 'vite'
import react from '@vitejs/plugin-react'
import { analytics } from './analytics'

// The app (app/) listens on `SERVER_PORT`, so this proxy reads the same variable (5250 when it isn't set). Hardcoding
// it would silently send every request to 5250 the moment anyone overrides it.
//
// `loadEnv` is Vite's own reader; the empty prefix takes shell variables too. It is used here for the dev server and
// the analytics switch only: nothing is exposed to the client.
export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, '..', '')
  const backend = `http://127.0.0.1:${env.SERVER_PORT || '5250'}`

  return {
    plugins: [react(), analytics(env.FLEETLAYER_ANALYTICS === '1')],
    build: {
      outDir: 'dist',
      rollupOptions: {
        input: { main: 'index.html' },
        // Fonts keep their own names (fonts/inter-latin-wght-normal.woff2), so the pages the server renders itself,
        // which have no bundle (app/src/waitlist.css), can point at them.
        output: {
          assetFileNames: ({ names }) =>
            names.some((n) => n.endsWith('.woff2')) ? 'fonts/[name][extname]' : 'assets/[name]-[hash][extname]',
        },
      },
    },
    server: {
      port: Number(env.VITE_PORT || 5173),
      // Hostnames besides localhost the dev server answers to, e.g. VITE_ALLOWED_HOSTS=docspring-dev.hs for a shared
      // dev machine.
      allowedHosts: env.VITE_ALLOWED_HOSTS ? env.VITE_ALLOWED_HOSTS.split(',') : undefined,
      proxy: {
        '/api': backend,
        '/auth': backend,
        '/status': backend,
        '/staff/waitlist.csv': backend,
      },
    },
  }
})
