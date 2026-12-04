// From VisualCI (Apache-2.0), changed: Fleetlayer's three hosts (no MCP server), read from the page's meta tags only.
// Fleetlayer's hosts: the site, the app and the API. Where they're separate, the server writes them into the app's page
// as meta tags (app/src/http/app_shell.rs: `fleetlayer-site-url`, `fleetlayer-app-url`, `fleetlayer-api-url`). With no
// tags (a dev server, an install on one host) one origin serves everything.
// Only the app's is used here.
type Name = 'app'

function configured(name: Name): string | null {
  if (typeof document === 'undefined') return null
  return document.querySelector(`meta[name="fleetlayer-${name}-url"]`)?.getAttribute('content') || null
}

function base(name: Name): string {
  const url = configured(name)
  if (url) return url.replace(/\/+$/, '')
  return typeof window === 'undefined' ? '' : window.location.origin
}

export const appUrl = (path = '/') => `${base('app')}${path}`

/** The app's host and any path, without the scheme, for showing an organization's address (`app.example.com`). */
export const appHost = () => base('app').replace(/^https?:\/\//, '')

/** Leave for another page, replacing this one in the history (a function of its own so tests can see it). */
export const leaveFor = (url: string) => window.location.replace(url)
