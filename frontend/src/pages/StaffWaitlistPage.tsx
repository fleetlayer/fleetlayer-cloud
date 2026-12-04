import { Link } from '@tanstack/react-router'
import { useStaffWaitlist } from '../api/hooks'
import type { WaitlistEntry } from '../api/types'
import { QueryState } from '../components/QueryState'
import { Empty, Pill } from '../components/ui'
import { fullDate, n, timeAgo } from '../lib/format'

const FOR: Record<NonNullable<WaitlistEntry['use_case']>, string> = { own: 'Own use', team: 'A team' }

/** Staff only: who joined the waitlist, newest first (the API sends the newest 1,000), and the CSV of everyone. */
export function StaffWaitlistPage() {
  const q = useStaffWaitlist()
  if (!q.data) return <QueryState error={q.error} isPending={q.isPending} />
  const { total, confirmed, last_7_days, entries } = q.data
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
      </dl>
      {entries.length === 0 ? (
        <Empty title="Nobody on the waitlist yet" />
      ) : (
        <div className="table-wrap">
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
              </tr>
            </thead>
            <tbody>
              {entries.map((e) => (
                <tr key={e.id}>
                  <td>{e.email}</td>
                  <td>{e.use_case ? FOR[e.use_case] : <span className="muted">—</span>}</td>
                  <td className="waitlist-note">{e.note || <span className="muted">—</span>}</td>
                  <td className="hide-sm">{e.handle || <span className="muted">—</span>}</td>
                  <td className="hide-sm">
                    {e.source === 'github' ? (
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
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  )
}
