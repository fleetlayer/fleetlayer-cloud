// From VisualCI (Apache-2.0), changed: the cloud's roles and what each can do.
import type { Role } from '../api/types'

/** The organization roles, one string each, as every screen shows them: the members table and the invite form, and
 * the staff page. `body` says what the role can do, under it in the role lists. */
const ROLES: { value: Role; label: string; body: string }[] = [
  { value: 'admin', label: 'Admin', body: 'Settings, billing and members.' },
  { value: 'member', label: 'Member', body: 'Uses the organization’s fleet.' },
  { value: 'read', label: 'Read', body: 'Looks only; changes nothing.' },
]

/** The role lists' options: each role with what it can do. */
export const ROLE_OPTIONS = ROLES.map((r) => ({ value: r.value, label: r.label, description: r.body }))

export const roleLabel = (role: Role) => ROLES.find((r) => r.value === role)?.label ?? role
