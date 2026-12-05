// From VisualCI (Apache-2.0), changed: no projects, setup checklist or GitLab instances; usage and members only.
import { Link, getRouteApi } from '@tanstack/react-router'
import { useMe, useOrg } from '../api/hooks'
import { HeardAboutCard } from '../components/HeardAboutCard'
import { Members } from '../components/Members'
import { QueryState } from '../components/QueryState'
import { n } from '../lib/format'

const route = getRouteApi('/_app/$org')

export function OrgPage() {
  const { org } = route.useParams()
  const q = useOrg(org)
  const me = useMe()

  if (!q.data) return <QueryState error={q.error} isPending={q.isPending} />
  const o = q.data

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>{o.name}</h1>
          <p className="muted">
            <span className="mono">{o.slug}</span> · your role: {o.role}
          </p>
        </div>
        <Link to="/$org/billing" params={{ org }} className="balance-chip" title="Plan, usage and billing">
          <span className="muted">{o.usage.plan.name}</span>
          <span className="mono balance-chip-num">
            {o.usage.unlimited ? n(o.usage.credits_this_month) : `${n(o.usage.credits_this_month)} / ${n(o.usage.included_credits)}`}
          </span>
          <span className="muted">credits this month</span>
        </Link>
      </div>

      {me.data?.heard_about_pending && me.data.heard_about_options && <HeardAboutCard options={me.data.heard_about_options} />}

      <Members
        org={org}
        members={o.members}
        invitations={o.invitations}
        isAdmin={o.role === 'admin'}
        canManageBilling={o.can_manage_billing ?? o.role === 'admin'}
      />
    </div>
  )
}
