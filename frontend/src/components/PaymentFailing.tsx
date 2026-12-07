import { Link } from '@tanstack/react-router'
import type { BillingSummary, Member } from '../api/types'
import { billingDate } from '../lib/billing'

/** The organization page's banner while a payment fails (sc-10760): by when it must be paid before the organization
 * loses its plan, and who can fix it. Stripe retries meanwhile, and the plan keeps working until then. */
export function PaymentFailing({
  org,
  name,
  billing,
  members,
  canPay,
  hostedPlane,
}: {
  org: string
  name: string
  billing: BillingSummary
  members: Member[]
  canPay: boolean
  hostedPlane: boolean
}) {
  if (billing.standing !== 'past_due') return null
  const owner = members.find((m) => m.billing_owner)
  const plan = billing.plan ? `the ${billing.plan.name} plan` : 'its plan'
  return (
    <section className="notice" data-tone="removed" role="alert" aria-label="Payment failed">
      <div>
        <strong>A payment for {name} failed.</strong>{' '}
        {billing.payment_due_by ? (
          <>
            Pay by <time dateTime={billing.payment_due_by}>{billingDate(billing.payment_due_by)}</time> to keep {plan}.
          </>
        ) : (
          `Pay soon to keep ${plan}.`
        )}{' '}
        {hostedPlane && 'After that it has no paid plan, and its hosted plane stops a week later. '}
        {canPay ? (
          <Link to="/$org/billing" params={{ org }}>
            Update the payment method
          </Link>
        ) : owner ? (
          `${owner.name}, its billing owner, can update the payment method.`
        ) : (
          'Its admins can update the payment method.'
        )}
      </div>
    </section>
  )
}
