import type { Plane } from '../api/types'

/** The plane's own https address, as its cell publishes it (`api_url`, sc-10918), for every command and link the
 * card hands out; only a cluster without TLS publishes none, and then the shown host stands in. */
export function planeUrl(plane: Plane): string {
  return (plane.api_url ?? `https://${plane.address}`).replace(/\/+$/, '')
}
