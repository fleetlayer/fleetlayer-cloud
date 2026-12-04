// From VisualCI (Apache-2.0), changed: GitHub only.
/** The forges Fleetlayer signs in with. */
export type ForgeName = 'github'

export const FORGE_LABELS: Record<ForgeName, string> = { github: 'GitHub' }

export const forgeLabel = (forge: string) => FORGE_LABELS[forge as ForgeName] ?? forge

export const isForge = (s: string): s is ForgeName => s in FORGE_LABELS
