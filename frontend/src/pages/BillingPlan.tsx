// The billing page's plan (sc-9579): one plan, priced per person a month, every member counted.
import { useCheckout } from '../api/hooks'
import type { Org, PlansData } from '../api/types'
import { errorMessage } from '../api/client'
import { Button, Pill } from '../components/ui'
import { billingDate } from '../lib/billing'
import { money } from '../lib/format'

/** How many people, and what that costs, in words: "3 people: $60 a month", or with a discount "3 people: $30 a
 * month with 50% off until 8 December 2027, then $60". */
function perPerson(people: number, cents: number, discount?: { percent_off: number; ends_at: string | null } | null) {
  const who = `${people} ${people === 1 ? 'person' : 'people'}`
  const full = money(people * cents)
  if (!discount) return `${who}: ${full} a month`
  const paid = money(Math.round((people * cents * (100 - discount.percent_off)) / 100))
  const until = discount.ends_at ? ` until ${billingDate(discount.ends_at)}, then ${full}` : ''
  return `${who}: ${paid} a month with ${discount.percent_off}% off${until}`
}

/** The plan, priced per person: subscribe through Stripe Checkout without a subscription. Every member counts, and the
 * subscription follows the member count. */
export function PlanOffer({ org, plans, canPay }: { org: Org; plans: PlansData; canPay: boolean }) {
  const b = org.billing
  const checkout = useCheckout(org.slug)
  const subscribed = b.standing === 'active' || b.standing === 'past_due'
  if (b.standing === 'staff') return <p className="muted">The Staff plan has no price and no limits.</p>
  const [p] = plans.plans
  if (!p) return null
  const people = subscribed ? (b.seats ?? b.people) : b.people
  const price = p.price_cents
  return (
    <>
      <ul className="plan-list">
        <li className="plan" data-current={subscribed || undefined}>
          <div>
            <div className="plan-name">
              {p.name} {subscribed && <Pill tone="accent">current</Pill>}
            </div>
            <div className="muted">
              {p.summary} {p.storage_gb} GB of storage per person, shared by the organization.
            </div>
          </div>
          <div className="plan-price">
            {price === null ? (
              <span className="muted">Price to come</span>
            ) : (
              <>
                <strong className="mono">{money(price)}</strong>
                <span className="muted">per person a month</span>
              </>
            )}
          </div>
          <div className="plan-action">
            {!subscribed && b.lapsed !== 'unpaid' && (
              <Button
                variant="primary"
                size="sm"
                disabled={!plans.stripe_enabled || !canPay}
                loading={checkout.isPending}
                onClick={() => checkout.mutate()}
              >
                Subscribe
              </Button>
            )}
          </div>
        </li>
      </ul>
      {price !== null && (
        <p className="muted hint">
          {perPerson(people, price, subscribed ? b.discount : null)}. Everyone in the organization counts, read-only
          members too. Nothing is charged when people join or leave: someone added is on the next monthly invoice for
          the rest of the month, and someone removed is credited there.
        </p>
      )}
      {price !== null && plans.beta && !subscribed && b.lapsed !== 'unpaid' && (
        <p className="muted hint">
          In the beta: {plans.beta.percent_off}% off for the first {plans.beta.months} months, so{' '}
          {money((price * (100 - plans.beta.percent_off)) / 100)} per person a month.
        </p>
      )}
      {!plans.stripe_enabled && <p className="muted hint">The plan can’t be bought here yet.</p>}
      {plans.stripe_enabled && b.standing === 'trial' && (
        <p className="muted hint">
          Subscribe now and the first charge comes when the trial ends, on {billingDate(b.trial_ends_at)} (or at once,
          in its last two days).
        </p>
      )}
      {plans.stripe_enabled && !canPay && (
        <p className="muted hint">Only admins and the billing owner can subscribe.</p>
      )}
      {checkout.isError && <p className="field-error">{errorMessage(checkout.error)}</p>}
    </>
  )
}
