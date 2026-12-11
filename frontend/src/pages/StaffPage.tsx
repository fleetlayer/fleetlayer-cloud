// From VisualCI (Apache-2.0), changed: links to the waitlist; open organization invitations to revoke.
import { Link } from '@tanstack/react-router'
import { errorMessage } from '../api/client'
import {
  useReleasePlaneName,
  useRevokeInvitation,
  useStaffInvitations,
  useStaffPlanes,
  useStaffSignups,
} from '../api/hooks'
import { QueryState } from '../components/QueryState'
import { roleLabel } from '../components/roles'
import { Button, Empty, Pill, TableWrap } from '../components/ui'
import { fullDate, timeAgo } from '../lib/format'

/** Staff only: the newest sign-ups and how each heard about Fleetlayer, then every open organization invitation. */
export function StaffPage() {
  const q = useStaffSignups()
  if (!q.data) return <QueryState error={q.error} isPending={q.isPending} />
  const list = q.data.signups
  return (
    <div className="page">
      <div className="page-head">
        <h1>Sign-ups</h1>
        <span className="row-actions">
          <Link to="/staff/waitlist" className="btn btn-secondary btn-sm">
            Waitlist
          </Link>
          <Link to="/staff/emails" className="btn btn-secondary btn-sm">
            Emails
          </Link>
          <Link to="/staff/feedback" className="btn btn-secondary btn-sm">
            Feedback
          </Link>
        </span>
      </div>
      {list.length === 0 ? (
        <Empty title="No sign-ups yet" />
      ) : (
        <TableWrap label="Sign-ups">
          <table className="tbl">
            <thead>
              <tr>
                <th>Who</th>
                <th>Heard about us</th>
                <th className="num">When</th>
              </tr>
            </thead>
            <tbody>
              {list.map((u) => (
                <tr key={u.email}>
                  <td>
                    <strong>{u.name}</strong> <span className="muted">{u.login ? `@${u.login}` : u.email}</span>
                  </td>
                  <td>{u.heard_about ?? <span className="muted">—</span>}</td>
                  <td className="num muted" title={fullDate(u.created_at)}>
                    {timeAgo(u.created_at)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </TableWrap>
      )}
      <OpenInvitations />
      <PlaneNames />
    </div>
  )
}

/** Invitations to organizations that still work: members bring teammates into the beta with them, so staff can see
 * each one and revoke it. */
function OpenInvitations() {
  const q = useStaffInvitations()
  const revoke = useRevokeInvitation()
  return (
    <section>
      <div className="section-head">
        <h2>Open invitations</h2>
      </div>
      {!q.data ? (
        <QueryState error={q.error} isPending={q.isPending} />
      ) : q.data.invitations.length === 0 ? (
        <Empty title="No open invitations" />
      ) : (
        <TableWrap label="Open invitations">
          <table className="tbl">
            <thead>
              <tr>
                <th>Invitee</th>
                <th>Organization</th>
                <th className="hide-sm">Sent by</th>
                <th className="num">Expires</th>
                <th className="num">
                  <span className="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {q.data.invitations.map((i) => (
                <tr key={i.id}>
                  <td>
                    <span className="mono">{i.invitee}</span> <Pill>{roleLabel(i.role)}</Pill>
                  </td>
                  <td>{i.organization.name}</td>
                  <td className="hide-sm">
                    {i.invited_by ?? <span className="muted">—</span>}
                    {i.sends > 1 && <span className="muted"> · sent {i.sends} times</span>}
                  </td>
                  <td className="num muted" title={fullDate(i.expires_at)}>
                    {timeAgo(i.expires_at)}
                  </td>
                  <td className="num">
                    <Button
                      size="sm"
                      variant="ghost"
                      loading={revoke.isPending && revoke.variables === i.id}
                      onClick={() => revoke.mutate(i.id)}
                    >
                      Revoke
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </TableWrap>
      )}
      {revoke.error && <p className="field-error">{errorMessage(revoke.error)}</p>}
    </section>
  )
}

/** Hosted planes asked for (sc-9535), while onboarding is on. A name held with nothing running behind it (a squatted
 * brand, an abandoned request) can be released: the row goes, the release is recorded, and anyone can take the name. */
function PlaneNames() {
  const q = useStaffPlanes()
  const release = useReleasePlaneName()
  if (q.data === null) return null
  return (
    <section>
      <div className="section-head">
        <h2>Plane names</h2>
      </div>
      {!q.data ? (
        <QueryState error={q.error} isPending={q.isPending} />
      ) : q.data.planes.length === 0 ? (
        <Empty title="No planes asked for yet" />
      ) : (
        <TableWrap label="Plane names">
          <table className="tbl">
            <thead>
              <tr>
                <th>Address</th>
                <th>Organization</th>
                <th className="hide-sm">Asked by</th>
                <th className="num">When</th>
                <th className="num">
                  <span className="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {q.data.planes.map((p) => (
                <tr key={p.id}>
                  <td>
                    <span className="mono">{p.address}</span> <Pill>{p.state}</Pill>
                  </td>
                  <td>{p.organization.name}</td>
                  <td className="hide-sm">{p.created_by ?? <span className="muted">—</span>}</td>
                  <td className="num muted" title={fullDate(p.created_at)}>
                    {timeAgo(p.created_at)}
                  </td>
                  <td className="num">
                    {q.data?.support_windows && p.sent && !p.deleted_at && (
                      <Link to="/staff/planes/$id/support" params={{ id: p.id }} className="btn btn-ghost btn-sm">
                        Support
                      </Link>
                    )}
                    {p.releasable && (
                      <Button
                        size="sm"
                        variant="ghost"
                        loading={release.isPending && release.variables === p.id}
                        onClick={() => {
                          if (
                            window.confirm(
                              `Release ${p.address}? ${p.organization.name} loses the name and anyone can take it.`,
                            )
                          )
                            release.mutate(p.id)
                        }}
                      >
                        Release
                      </Button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </TableWrap>
      )}
      {release.error && <p className="field-error">{errorMessage(release.error)}</p>}
    </section>
  )
}
