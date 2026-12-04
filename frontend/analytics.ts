// From VisualCI (Apache-2.0), changed: the app's page only, and no Plausible site yet.
import type { Plugin } from 'vite'

// Plausible (DocSpring's self-hosted instance at pa.docspring.com), the snippet exactly as Plausible gives it. Only
// production builds get it: CI's image build sets FLEETLAYER_ANALYTICS=1, so dev servers and local previews send nothing.
const snippet = (id: string) => `<!-- Privacy-friendly analytics by Plausible -->
<script async src="https://pa.docspring.com/js/${id}.js"></script>
<script>
  window.plausible=window.plausible||function(){(plausible.q=plausible.q||[]).push(arguments)},plausible.init=plausible.init||function(i){plausible.o=i||{}};
  plausible.init()
</script>`

/** The app's Plausible site (`pa-…`). Empty until Fleetlayer cloud has a site of its own: nothing is added. */
export const APP_SCRIPT = ''

/** `enabled`: FLEETLAYER_ANALYTICS is 1 (vite.config.ts reads it with loadEnv). */
export function analytics(enabled: boolean): Plugin {
  return {
    name: 'fleetlayer-analytics',
    apply: 'build',
    transformIndexHtml(html) {
      if (!enabled || !APP_SCRIPT) return html
      return html.replace('</head>', `${snippet(APP_SCRIPT)}\n  </head>`)
    },
  }
}
