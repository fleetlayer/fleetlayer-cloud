import type { Plane } from './types'

/** A plane that's on its way and will move on by itself: kept and about to start, starting, or running and waiting
 * for its owner to set it up. The page follows it until it settles (sc-10923). */
export function planeUnsettled(plane: Plane, open: boolean): boolean {
  const setUp = plane.setup?.plane_id != null || plane.setup?.has_root
  if (plane.lapse || plane.problem) return false
  return (plane.state === 'requested' && open) || plane.state === 'creating' || (plane.state === 'ready' && !setUp)
}
