import { Link } from '@tanstack/react-router'
import type { BillingSummary } from '../api/types'

/** The billing page's standing for a lapsed organization: no plan, and why. A payment not made in time leaves the
 * subscription live in Stripe, so paying its open invoice brings the plan back (no second subscription is offered);
 * otherwise the trial or the subscription ended, and subscribing starts again. */
export function Lapsed({ org, billing, canPay }: { org: string; billing: BillingSummary; canPay: boolean }) {
  return (
    <>
      <div className="balance-big">No plan</div>
      {billing.lapsed === 'unpaid' ? (
        <p className="notice" data-tone="removed">
          {/* One child: a notice lays its children out side by side */}
          <span>
            A payment wasn’t made in time, so the plan has stopped.{' '}
            {canPay ? (
              <>
                Pay the open invoice in{' '}
                <Link to="/$org/billing/invoices" params={{ org }}>
                  Invoices
                </Link>{' '}
                to get it back.
              </>
            ) : (
              'Paying the open invoice brings it back.'
            )}
          </span>
        </p>
      ) : (
        <p className="notice" data-tone="changed">
          {billing.lapsed === 'ended' ? 'The subscription has ended.' : 'The trial is over.'} Subscribe to keep going.
        </p>
      )}
    </>
  )
}

/** A lapsed organization has no storage. An unpaid subscription keeps its packs in Stripe, so they come back with the
 * plan once its invoice is paid; a trial or subscription that ended has none. */
export function lapsedStorage(lapsed: BillingSummary['lapsed'], packs: number) {
  if (lapsed !== 'unpaid') return '(none until it subscribes)'
  if (packs === 0) return '(none until the open invoice is paid)'
  return `(none until the open invoice is paid, when its ${packs} storage ${packs === 1 ? 'pack comes' : 'packs come'} back)`
}
