import { Link } from '@tanstack/react-router'
import { useInviteFromWaitlist, useStaffWaitlist } from '../api/hooks'
import { errorMessage } from '../api/client'
import type { WaitlistEntry, WaitlistWeek } from '../api/types'
import { QueryState } from '../components/QueryState'
import { Button, Empty, Pill, TableWrap } from '../components/ui'
import { fullDate, n, timeAgo } from '../lib/format'

const FOR: Record<NonNullable<WaitlistEntry['use_case']>, string> = { own: 'Own use', team: 'A team' }

/** Staff only: who joined the waitlist, newest first (the API sends the newest 1,000), the CSV of everyone, and an
 * invitation to the beta for a confirmed address. */
export function StaffWaitlistPage() {
  const q = useStaffWaitlist()
  const invite = useInviteFromWaitlist()
  if (!q.data) return <QueryState error={q.error} isPending={q.isPending} />
  const { total, confirmed, last_7_days, invited, joined, weeks, entries } = q.data
  return (
    <div className="page">
      <div className="page-head">
        <h1>Waitlist</h1>
        <span className="row-actions">
          {/* A plain link: the server sends the file with the session cookie */}
          <a href="/staff/waitlist.csv" className="btn btn-secondary btn-sm" download>
            Download CSV
          </a>
          <Link to="/staff" className="btn btn-secondary btn-sm">
            Sign-ups
          </Link>
        </span>
      </div>
      <dl className="waitlist-totals">
        <div>
          <dt className="muted">Total</dt>
          <dd className="mono">{n(total)}</dd>
        </div>
        <div>
          <dt className="muted">Confirmed</dt>
          <dd className="mono">{n(confirmed)}</dd>
        </div>
        <div>
          <dt className="muted">Last 7 days</dt>
          <dd className="mono">{n(last_7_days)}</dd>
        </div>
        <div>
          <dt className="muted">Invited</dt>
          <dd className="mono">{n(invited)}</dd>
        </div>
        <div>
          <dt className="muted">Joined</dt>
          <dd className="mono">{n(joined)}</dd>
        </div>
      </dl>
      {weeks.length > 0 && <Weeks weeks={weeks} />}
      {invite.isError && (
        <p className="field-error" role="alert">
          {errorMessage(invite.error)}
        </p>
      )}
      {entries.length === 0 ? (
        <Empty title="Nobody on the waitlist yet" />
      ) : (
        <TableWrap label="Waitlist">
          <table className="tbl">
            <thead>
              <tr>
                <th>Email</th>
                <th>For</th>
                <th>Note</th>
                <th className="hide-sm">Handle</th>
                <th className="hide-sm">Source</th>
                <th className="num">Joined</th>
                <th className="num">Confirmed</th>
                <th className="num">Beta</th>
              </tr>
            </thead>
            <tbody>
              {entries.map((e) => (
                <tr key={e.id}>
                  <td>{e.email}</td>
                  <td>{e.use_case ? FOR[e.use_case] : <span className="muted">—</span>}</td>
                  <td className="waitlist-note">
                    {e.invited_to && <Pill tone="info">Invited to {e.invited_to}</Pill>} {e.note}
                    {!e.note && !e.invited_to && <span className="muted">—</span>}
                  </td>
                  <td className="hide-sm">{e.handle || <span className="muted">—</span>}</td>
                  <td className="hide-sm">
                    {e.source === 'google' ? (
                      'Google'
                    ) : e.source === 'github' ? (
                      <span title={e.github_login ? `@${e.github_login}` : undefined}>
                        GitHub{e.github_login && <span className="muted"> @{e.github_login}</span>}
                      </span>
                    ) : (
                      'Form'
                    )}
                  </td>
                  <td className="num muted" title={fullDate(e.created_at)}>
                    {timeAgo(e.created_at)}
                  </td>
                  <td className="num">
                    {e.confirmed_at ? (
                      <span className="muted" title={fullDate(e.confirmed_at)}>
                        {timeAgo(e.confirmed_at)}
                      </span>
                    ) : (
                      <Pill>Not yet</Pill>
                    )}
                  </td>
                  <td className="num">
                    <InviteCell
                      entry={e}
                      pending={invite.isPending && invite.variables === e.id}
                      onInvite={() => invite.mutate(e.id)}
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </TableWrap>
      )}
    </div>
  )
}

const WEEK = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' })

/** Each week's joins against how many of them confirmed, from our own counts: no analytics. */
function Weeks({ weeks }: { weeks: WaitlistWeek[] }) {
  return (
    <TableWrap label="Joined and confirmed by week">
      <table className="tbl waitlist-weeks">
        <thead>
          <tr>
            <th>Week of</th>
            <th className="num">Joined</th>
            <th className="num">Confirmed</th>
            <th className="num">Rate</th>
          </tr>
        </thead>
        <tbody>
          {weeks.map((w) => (
            <tr key={w.week}>
              <td className="week">{WEEK.format(new Date(`${w.week}T00:00:00Z`))}</td>
              <td className="num mono">{n(w.submitted)}</td>
              <td className="num mono">{n(w.confirmed)}</td>
              <td className="num mono muted">
                {w.submitted ? `${Math.round((100 * w.confirmed) / w.submitted)}%` : '—'}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </TableWrap>
  )
}

/** A row's beta invitation: none yet (Invite, once the address is confirmed), or when it went (Resend). */
function InviteCell({ entry, pending, onInvite }: { entry: WaitlistEntry; pending: boolean; onInvite: () => void }) {
  if (!entry.confirmed_at) return <span className="muted">—</span>
  if (!entry.invited_at) {
    return (
      <Button size="sm" loading={pending} onClick={onInvite}>
        Invite
      </Button>
    )
  }
  return (
    <span className="row-actions">
      <span
        className="muted"
        title={`Sent ${fullDate(entry.invited_at)}${entry.invite_expires_at ? `; works until ${fullDate(entry.invite_expires_at)}` : ''}`}
      >
        Invited {timeAgo(entry.invited_at)}
      </span>
      <Button size="sm" loading={pending} onClick={onInvite}>
        Resend
      </Button>
    </span>
  )
}
