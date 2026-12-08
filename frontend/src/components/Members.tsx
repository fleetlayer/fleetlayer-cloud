// From VisualCI (Apache-2.0), changed: no memberships follow repository permissions; invitations expire and resend.
import { useState } from 'react'
import { useNavigate } from '@tanstack/react-router'
import { errorMessage } from '../api/client'
import {
  useInvite,
  useLeaveOrg,
  useRemoveMember,
  useResendInvitation,
  useSetBillingOwner,
  useUpdateMember,
  useWithdrawInvitation,
} from '../api/hooks'
import type { Invitation, Member, MemberSource, Role } from '../api/types'
import { Avatar, Button, Help, Pill, TableWrap } from './ui'
import { fullDate, timeAgo } from '../lib/format'

const ROLES: { value: Role; label: string; body: string }[] = [
  { value: 'admin', label: 'Admin', body: 'Settings, billing and members.' },
  { value: 'member', label: 'Member', body: 'Uses the organization’s fleet.' },
  { value: 'read', label: 'Read', body: 'Looks only; changes nothing.' },
]

const SOURCE: Record<MemberSource, string> = {
  invite: 'Invited',
  staff: 'Added by support',
  created: 'Created the organization',
}

/** An organization's people: role and where each one's access came from, invitations, its billing owner, and (for
 * admins) changes. Only the billing owner hands their role to another member, and only they change their own role
 * until then. Anyone leaves, except the billing owner and the last admin (sc-10760). */
export function Members({
  org,
  members,
  invitations,
  isAdmin,
  subscribed = false,
}: {
  org: string
  members: Member[]
  invitations: Invitation[]
  isAdmin: boolean
  /** The organization pays per person (sc-9579): say what a new member costs. */
  subscribed?: boolean
}) {
  const update = useUpdateMember(org)
  const remove = useRemoveMember(org)
  const setOwner = useSetBillingOwner(org)
  const leave = useLeaveOrg(org)
  const navigate = useNavigate()
  const withdraw = useWithdrawInvitation(org)
  const resend = useResendInvitation(org)
  const [confirming, setConfirming] = useState<string | null>(null)
  const actionError = update.error ?? remove.error ?? setOwner.error ?? leave.error ?? resend.error ?? withdraw.error
  const owner = members.some((m) => m.you && m.billing_owner)
  // An organization keeps at least one admin: the last one can't be demoted or removed here.
  const admins = members.filter((m) => m.role === 'admin').length

  return (
    <section>
      <div className="section-head">
        <h2>
          Members{' '}
          <Help>
            Invite people by email address or GitHub login. They accept when they next sign in, within 7 days; send an
            expired invitation again to give them another 7.
          </Help>
        </h2>
      </div>

      {isAdmin && <InviteForm org={org} />}
      {isAdmin && subscribed && (
        <p className="muted hint">
          Everyone who joins counts as a person on the plan, read-only members too. Nothing is charged when they join:
          they’re on the next monthly invoice, for the rest of the month.
        </p>
      )}

      <TableWrap label="Members">
        <table className="tbl">
          <thead>
            <tr>
              <th>Person</th>
              <th>Role</th>
              <th className="hide-sm">Access from</th>
              <th className="num">
                <span className="sr-only">Actions</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {members.map((m) => {
              const lastAdmin = m.role === 'admin' && admins === 1
              // Someone else's role while they're the billing owner stays theirs to change
              const roleLocked = lastAdmin || (m.billing_owner === true && !m.you)
              return (
                <tr key={m.id}>
                  <td>
                    <span className="member">
                      <Avatar name={m.name} url={m.avatar_url} size={22} />
                      <span>
                        <strong>{m.name}</strong> {m.you && <span className="muted">(you)</span>}{' '}
                        <span className="muted">{m.login ? `@${m.login}` : m.email}</span>
                      </span>
                      {m.billing_owner && (
                        <Pill title="Looks after the bill: plans, payment methods, invoices and billing emails">
                          Billing owner
                        </Pill>
                      )}
                    </span>
                  </td>
                  <td>
                    {isAdmin && !roleLocked ? (
                      <select
                        className="input input-short"
                        aria-label={`Role for ${m.name}`}
                        value={m.role}
                        disabled={update.isPending}
                        onChange={(e) => update.mutate({ id: m.id, role: e.target.value as Role })}
                      >
                        {ROLES.map((r) => (
                          <option key={r.value} value={r.value}>
                            {r.label}
                          </option>
                        ))}
                      </select>
                    ) : (
                      <Pill tone={m.role === 'admin' ? 'accent' : 'neutral'}>{m.role}</Pill>
                    )}
                  </td>
                  <td className="hide-sm muted" title={fullDate(m.since)}>
                    {SOURCE[m.source] ?? m.source}
                  </td>
                  <td className="num">
                    <span className="row-actions">
                      {owner && !m.billing_owner && (
                        <Button
                          size="sm"
                          variant="ghost"
                          loading={setOwner.isPending && setOwner.variables === m.id}
                          onClick={() => setOwner.mutate(m.id)}
                        >
                          Make billing owner
                        </Button>
                      )}
                      {m.you ? (
                        <LeaveButton
                          member={m}
                          lastAdmin={lastAdmin}
                          confirming={confirming === m.id}
                          pending={leave.isPending}
                          onAsk={() => setConfirming(m.id)}
                          onKeep={() => setConfirming(null)}
                          onLeave={() => leave.mutate(undefined, { onSuccess: () => navigate({ to: '/' }) })}
                        />
                      ) : !isAdmin || m.billing_owner ? null : lastAdmin ? (
                        <span className="muted" title="Make someone else an admin first">
                          Only admin
                        </span>
                      ) : confirming === m.id ? (
                        <span className="confirm">
                          <Button
                            size="sm"
                            variant="danger"
                            loading={remove.isPending}
                            onClick={() => remove.mutate(m.id, { onSettled: () => setConfirming(null) })}
                          >
                            Remove
                          </Button>
                          <Button size="sm" variant="ghost" onClick={() => setConfirming(null)}>
                            Keep
                          </Button>
                        </span>
                      ) : (
                        <Button size="sm" variant="ghost" onClick={() => setConfirming(m.id)}>
                          Remove
                        </Button>
                      )}
                    </span>
                  </td>
                </tr>
              )
            })}
            {invitations.map((i) => (
              <tr key={i.id}>
                <td>
                  <span className="mono">{i.invitee}</span>{' '}
                  <span className="muted">invited {timeAgo(i.created_at)}</span>
                  {i.waits_for_staff && (
                    <p className="muted invite-waits">
                      New to Fleetlayer, so they wait on the waitlist until we let them in: hosted Fleetlayer is
                      invite-only for now.
                    </p>
                  )}
                </td>
                <td>
                  <Pill>{i.role}</Pill>
                </td>
                <td className="hide-sm muted">
                  {i.expired ? (
                    <Pill>Expired</Pill>
                  ) : i.expires_at ? (
                    <span title={fullDate(i.expires_at)}>Expires {timeAgo(i.expires_at)}</span>
                  ) : (
                    'Joins at sign-in'
                  )}
                </td>
                {isAdmin && (
                  <td className="num">
                    <span className="row-actions">
                      <Button
                        size="sm"
                        variant="ghost"
                        loading={resend.isPending && resend.variables === i.id}
                        onClick={() => resend.mutate(i.id)}
                      >
                        {i.expired ? 'Send again' : 'Resend'}
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        loading={withdraw.isPending && withdraw.variables === i.id}
                        onClick={() => withdraw.mutate(i.id)}
                      >
                        Withdraw
                      </Button>
                    </span>
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </TableWrap>
      {actionError && <p className="field-error">{errorMessage(actionError)}</p>}
    </section>
  )
}

function InviteForm({ org }: { org: string }) {
  const invite = useInvite(org)
  const [invitee, setInvitee] = useState('')
  const [role, setRole] = useState<Role>('member')
  const [sent, setSent] = useState<string | null>(null)
  return (
    <div className="invite">
      <form
        className="input-row invite-row"
        onSubmit={(e) => {
          e.preventDefault()
          const who = invitee.trim()
          if (!who) return
          invite.mutate(
            { invitee: who, role },
            {
              onSuccess: () => {
                setSent(who)
                setInvitee('')
              },
            },
          )
        }}
      >
        <input
          className="input"
          aria-label="Email address or GitHub login"
          placeholder="Email address or GitHub login"
          value={invitee}
          onChange={(e) => {
            setSent(null)
            setInvitee(e.target.value)
          }}
        />
        <select className="input" aria-label="Role" value={role} onChange={(e) => setRole(e.target.value as Role)}>
          {ROLES.map((r) => (
            <option key={r.value} value={r.value} title={r.body}>
              {r.label}
            </option>
          ))}
        </select>
        <Button type="submit" variant="primary" loading={invite.isPending} disabled={!invitee.trim()}>
          Invite
        </Button>
      </form>
      {invite.error && <p className="field-error">{errorMessage(invite.error)}</p>}
      {sent && !invite.error && (
        <p className="hint" role="status">
          Invited {sent}. They join when they next sign in.
        </p>
      )}
    </div>
  )
}

/** The viewer's own row: leave the organization, once confirmed; or why they can't yet. */
function LeaveButton(p: {
  member: Member
  lastAdmin: boolean
  confirming: boolean
  pending: boolean
  onAsk: () => void
  onKeep: () => void
  onLeave: () => void
}) {
  if (p.lastAdmin) {
    return (
      <span className="muted" title="Make someone else an admin first">
        Only admin
      </span>
    )
  }
  if (p.member.billing_owner) {
    return (
      <span className="muted" title="Make someone else the billing owner first">
        Can’t leave yet
      </span>
    )
  }
  if (!p.confirming) {
    return (
      <Button size="sm" variant="ghost" onClick={p.onAsk}>
        Leave
      </Button>
    )
  }
  return (
    <span className="confirm">
      <Button size="sm" variant="danger" loading={p.pending} onClick={p.onLeave}>
        Leave
      </Button>
      <Button size="sm" variant="ghost" onClick={p.onKeep}>
        Stay
      </Button>
    </span>
  )
}
