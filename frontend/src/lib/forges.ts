// From VisualCI (Apache-2.0), changed: GitHub and Google only.
/** The providers Fleetlayer signs in with. */
export type ForgeName = 'github' | 'google'

export const FORGE_LABELS: Record<ForgeName, string> = { github: 'GitHub', google: 'Google' }

export const forgeLabel = (forge: string) => FORGE_LABELS[forge as ForgeName] ?? forge

export const isForge = (s: string): s is ForgeName => s in FORGE_LABELS
