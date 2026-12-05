// From VisualCI (Apache-2.0), changed: no projects, setup checklist or GitLab instances; usage and members only.
import { Link, getRouteApi } from '@tanstack/react-router'
import { useMe, useOrg, usePlanes } from '../api/hooks'
import { PlaneCard } from '../components/PlaneCard'
import { HeardAboutCard } from '../components/HeardAboutCard'
import { Members } from '../components/Members'
import { QueryState } from '../components/QueryState'
import { n } from '../lib/format'

const route = getRouteApi('/_app/$org')

export function OrgPage() {
  const { org } = route.useParams()
  const q = useOrg(org)
  const me = useMe()
  const planes = usePlanes(org)

  if (!q.data) return <QueryState error={q.error} isPending={q.isPending} />
  const o = q.data

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>{o.name}</h1>
          <p className="muted">
            <span className="mono">{o.slug}</span> · your role: {o.role}
            {planes.data?.self_hosted && !planes.data.planes[0] && (
              <>
                {' · '}control plane: self-hosted
                {planes.data.can_create && (
                  <>
                    {' ('}
                    <Link to="/$org/start" params={{ org }}>
                      change
                    </Link>
                    {')'}
                  </>
                )}
              </>
            )}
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

      {planes.data?.planes[0] ? (
        <PlaneCard plane={planes.data.planes[0]} />
      ) : planes.data?.can_create && !planes.data.self_hosted ? (
        <section className="panel" aria-labelledby="plane-start">
          <h2 id="plane-start">Set up your control plane</h2>
          <p className="muted">Choose where it runs: hosted by us, or on a machine of your own.</p>
          <div>
            <Link to="/$org/start" params={{ org }} className="btn btn-primary">
              Get started
            </Link>
          </div>
        </section>
      ) : null}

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
