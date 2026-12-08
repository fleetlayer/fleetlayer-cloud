// Support access windows in the staff console (sc-10773): a plane's windows, relaying an ask or a close the staff
// member signed with `fleetlayer support … --print`, and following a window while an owner decides.
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { get, post } from './client'

export type WindowState = 'waiting' | 'open' | 'denied' | 'expired' | 'closed'

/** A support window, as the plane answers it. */
export interface SupportWindow {
  id: string
  state: WindowState
  /** Who decides it while it waits: an owner in the app, or nobody yet. */
  decides: string | null
  staff: string
  staff_name: string
  agent: boolean
  key_fingerprint: string
  ticket: string
  reason: string
  minutes: number
  asked_at: string
  decided_at: string | null
  opened_at: string | null
  ends_at: string | null
  closed_at: string | null
  closed_by: 'owner' | 'staff' | 'unsigned' | null
}

export interface SupportWindows {
  plane: {
    id: string
    name: string
    address: string
    /** Null until the owner has set the plane up: nothing to read before that. */
    plane_id: string | null
    organization: { slug: string; name: string }
  }
  /** The signed-in staff member's pid, which their certificate must name. */
  you: string
  windows: SupportWindow[]
}

/** A window that can still change: an owner may decide it, or it may close. */
export function isLive(w: SupportWindow) {
  return w.state === 'waiting' || w.state === 'open'
}

const base = (plane: string) => `/api/ui/staff/planes/${encodeURIComponent(plane)}/support-windows`
const listKey = (plane: string) => ['staff', 'support-windows', plane]

/** Staff: the plane's windows, newest first. */
export function useSupportWindows(plane: string) {
  return useQuery({ queryKey: listKey(plane), queryFn: () => get<SupportWindows>(base(plane)) })
}

/** Staff: one window, asked every 5 seconds while it can still change. */
export function useSupportWindow(plane: string, initial: SupportWindow) {
  return useQuery({
    queryKey: [...listKey(plane), initial.id],
    queryFn: async () => (await get<{ window: SupportWindow }>(`${base(plane)}/${initial.id}`)).window,
    initialData: initial,
    enabled: isLive(initial),
    refetchInterval: (q) => (q.state.data && isLive(q.state.data) ? 5_000 : false),
  })
}

/** Staff: relay the ask they signed. */
export function useAskSupportWindow(plane: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (signed: string) => post<{ window: SupportWindow }>(base(plane), { signed }),
    // A refusal can name the window already there, which the list then shows
    onSettled: () => qc.invalidateQueries({ queryKey: listKey(plane) }),
  })
}

/** Staff: close a window early, with the close they signed, or unsigned (`signed` null). */
export function useCloseSupportWindow(plane: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (v: { id: string; signed: string | null }) =>
      post<{ window: SupportWindow }>(`${base(plane)}/${v.id}/close`, { signed: v.signed }),
    onSettled: () => qc.invalidateQueries({ queryKey: listKey(plane) }),
  })
}
