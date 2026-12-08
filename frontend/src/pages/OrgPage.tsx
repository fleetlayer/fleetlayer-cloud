// From VisualCI (Apache-2.0), changed: no projects, setup checklist or GitLab instances; the plan and members only.
import { Link, getRouteApi } from '@tanstack/react-router'
import { useMe, useOrg, usePlanes } from '../api/hooks'
import { PlaneCard } from '../components/PlaneCard'
import { HeardAboutCard } from '../components/HeardAboutCard'
import { PaymentFailing } from '../components/PaymentFailing'
import { Members } from '../components/Members'
import { DeleteOrg } from '../components/DeleteOrg'
import { QueryState } from '../components/QueryState'
import { billingLabel } from '../lib/billing'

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
        <Link to="/$org/billing" params={{ org }} className="balance-chip" title="Plan and billing">
          <span className="muted">Plan</span>
          <span className="balance-chip-num">{billingLabel(o.billing)}</span>
        </Link>
      </div>

      <PaymentFailing
        org={org}
        name={o.name}
        billing={o.billing}
        members={o.members}
        canPay={o.can_manage_billing ?? o.role === 'admin'}
        hostedPlane={Boolean(planes.data?.planes[0])}
      />

      {planes.data?.planes[0] ? (
        <PlaneCard
          plane={planes.data.planes[0]}
          org={org}
          isAdmin={o.role === 'admin'}
          open={planes.data.hosted_open}
        />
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

      {/* After the next step, not above it (the first-customer walk) */}
      {me.data?.heard_about_pending && me.data.heard_about_options && (
        <HeardAboutCard options={me.data.heard_about_options} />
      )}

      <Members
        org={org}
        members={o.members}
        invitations={o.invitations}
        isAdmin={o.role === 'admin'}
        subscribed={o.billing.standing === 'active' || o.billing.standing === 'past_due'}
      />
      {o.role === 'admin' && (
        <DeleteOrg
          org={org}
          name={o.name}
          blocked={o.delete_blocked ?? null}
          plan={o.billing.standing === 'staff' ? null : (o.billing.plan?.name ?? null)}
        />
      )}
    </div>
  )
}
