// From VisualCI (Apache-2.0), changed: hosted plans with a trial (sc-9503); no credits, packs, usage tab or rates.
import { useState } from 'react'
import { Link, useParams } from '@tanstack/react-router'
import {
  useAddPaymentMethod,
  useBillingPortal,
  useCheckout,
  useInvoices,
  useMakeDefaultMethod,
  useOrg,
  usePaymentMethods,
  useBillingEmail,
  usePlans,
  useRemoveMethod,
  useSetRenewal,
} from '../api/hooks'
import type { BillingSummary, Org, PlansData } from '../api/types'
import { QueryState } from '../components/QueryState'
import { Button, ErrorBox, Help, Pill, Skeleton } from '../components/ui'
import { errorMessage } from '../api/client'
import { billingDate, daysLeft } from '../lib/billing'
import { fullDate, money } from '../lib/format'

/** The billing tabs, each at its own address: /$org/billing, /$org/billing/invoices and so on. */
export type BillingTab = 'plan' | 'payment-methods' | 'invoices'

const TABS: { id: BillingTab; label: string; to: string; admin?: boolean }[] = [
  { id: 'plan', label: 'Plan', to: '/$org/billing' },
  { id: 'payment-methods', label: 'Payment methods', to: '/$org/billing/payment-methods', admin: true },
  { id: 'invoices', label: 'Invoices', to: '/$org/billing/invoices', admin: true },
]

export function BillingPage({ tab }: { tab: BillingTab }) {
  const { org } = useParams({ strict: false }) as { org: string }
  const q = useOrg(org)
  const plans = usePlans()

  if (!q.data) return <QueryState error={q.error} isPending={q.isPending} />
  const o = q.data
  // Admins and the billing owner
  const canPay = o.can_manage_billing ?? o.role === 'admin'

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>
            Billing{' '}
            <Help>
              A monthly plan for the organization, after a trial. Admins and the billing owner choose it, and can stop it
              renewing at any time.
            </Help>
          </h1>
        </div>
      </div>

      <nav className="tabs" aria-label="Billing sections">
        {TABS.filter((t) => canPay || !t.admin).map((t) => (
          <Link key={t.id} to={t.to} params={{ org }} data-active={tab === t.id || undefined}>
            {t.label}
          </Link>
        ))}
      </nav>

      {tab === 'payment-methods' && canPay && <PaymentMethods org={org} />}
      {tab === 'invoices' && canPay && <Invoices org={org} />}

      {tab === 'plan' && (
        <>
          <div className="billing-grid">
            <StandingPanel org={o} canPay={canPay} />
            <section className="plans">
              <h2>Plans</h2>
              {plans.isPending && <Skeleton lines={3} height={52} />}
              {plans.isError && <ErrorBox error={plans.error} />}
              {plans.data && <PlanList org={o} plans={plans.data} canPay={canPay} />}
            </section>
          </div>
          {canPay && <BillingEmail org={o.slug} current={o.billing_email} />}
        </>
      )}
    </div>
  )
}

/** Where the organization stands: its trial, its plan and renewal, a failed payment, or no plan. */
function StandingPanel({ org, canPay }: { org: Org; canPay: boolean }) {
  const b: BillingSummary = org.billing
  const renewal = useSetRenewal(org.slug)
  const portal = useBillingPortal(org.slug)
  const [confirming, setConfirming] = useState(false)
  const subscribed = b.standing === 'active' || b.standing === 'past_due'
  return (
    <section className="panel usage-panel">
      <div className="muted">Plan</div>
      {b.standing === 'staff' && (
        <>
          <div className="balance-big">Staff</div>
          <div className="muted">DocSpring’s own organization, never billed.</div>
        </>
      )}
      {b.standing === 'trial' && (
        <>
          <div className="balance-big">Trial</div>
          <div className="muted">
            Ends {billingDate(b.trial_ends_at)} ({daysLeft(b.trial_ends_at) === 0 ? 'today' : `${daysLeft(b.trial_ends_at)} days left`}).
            No card needed until you choose a plan.
          </div>
        </>
      )}
      {b.standing === 'lapsed' && (
        <>
          <div className="balance-big">No plan</div>
          <p className="notice" data-tone="changed">
            The trial is over. Choose a plan to keep going.
          </p>
        </>
      )}
      {!subscribed && b.billing_problem && (
        <p className="notice" data-tone="removed">
          {b.billing_problem}
        </p>
      )}
      {subscribed && (
        <>
          <div className="balance-big">{b.plan?.name ?? 'Subscribed'}</div>
          {b.renews_at && (
            <div className="muted">
              {b.cancel_at_period_end
                ? `Ends ${billingDate(b.renews_at)}: it won’t renew, and nothing more is charged.`
                : b.trialing
                  ? `In the trial: first charged ${billingDate(b.renews_at)}.`
                  : `Renews ${billingDate(b.renews_at)}.`}
            </div>
          )}
          {b.billing_problem && (
            <p className="notice" data-tone="removed">
              {b.billing_problem}
            </p>
          )}
          {canPay && (
            <div className="row-actions">
              <Button size="sm" loading={portal.isPending} onClick={() => portal.mutate()}>
                Manage billing
              </Button>
              {b.cancel_at_period_end ? (
                <Button size="sm" variant="ghost" loading={renewal.isPending} onClick={() => renewal.mutate(false)}>
                  Keep renewing
                </Button>
              ) : confirming ? (
                <>
                  <Button
                    size="sm"
                    variant="danger"
                    loading={renewal.isPending}
                    onClick={() => renewal.mutate(true, { onSettled: () => setConfirming(false) })}
                  >
                    Stop renewal
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => setConfirming(false)}>
                    Keep it
                  </Button>
                </>
              ) : (
                <Button size="sm" variant="ghost" onClick={() => setConfirming(true)}>
                  Cancel renewal
                </Button>
              )}
            </div>
          )}
          {confirming && (
            <p className="muted hint">
              It runs to {b.renews_at ? billingDate(b.renews_at) : 'the end of the period'}, then stops. Nothing is
              deleted.
            </p>
          )}
          {(renewal.isError || portal.isError) && (
            <p className="field-error">{errorMessage(renewal.error ?? portal.error)}</p>
          )}
        </>
      )}
    </section>
  )
}

/** The plans: choose one (Stripe Checkout) without a subscription, or switch in Stripe's portal with one. */
function PlanList({ org, plans, canPay }: { org: Org; plans: PlansData; canPay: boolean }) {
  const b = org.billing
  const checkout = useCheckout(org.slug)
  const portal = useBillingPortal(org.slug)
  const subscribed = b.standing === 'active' || b.standing === 'past_due'
  if (b.standing === 'staff') return <p className="muted">The Staff plan has no price and no limits.</p>
  return (
    <>
      <ul className="plan-list">
        {plans.plans.map((p) => {
          const current = subscribed && p.id === b.plan?.id
          return (
            <li key={p.id} className="plan" data-current={current || undefined}>
              <div>
                <div className="plan-name">
                  {p.name} {current && <Pill tone="accent">current</Pill>}
                </div>
                <div className="muted">{p.summary}</div>
              </div>
              <div className="plan-price">
                {p.price_cents === null ? (
                  <span className="muted">Price to come</span>
                ) : (
                  <>
                    <strong className="mono">{money(p.price_cents)}</strong>
                    <span className="muted">a month</span>
                  </>
                )}
              </div>
              <div className="plan-action">
                {!current && subscribed && (
                  <Button size="sm" disabled={!canPay} loading={portal.isPending} onClick={() => portal.mutate()}>
                    Switch
                  </Button>
                )}
                {!subscribed && (
                  <Button
                    variant="primary"
                    size="sm"
                    disabled={!plans.stripe_enabled || !canPay}
                    loading={checkout.isPending && checkout.variables === p.id}
                    onClick={() => checkout.mutate(p.id)}
                  >
                    Choose
                  </Button>
                )}
              </div>
            </li>
          )
        })}
      </ul>
      {!plans.stripe_enabled && <p className="muted hint">Plans can’t be bought here yet.</p>}
      {plans.stripe_enabled && !plans.prices_decided && (
        <p className="muted hint">Stripe test mode: these prices are placeholders.</p>
      )}
      {plans.stripe_enabled && b.standing === 'trial' && (
        <p className="muted hint">
          Choose a plan now and the first charge comes when the trial ends, on {billingDate(b.trial_ends_at)} (or at once,
          in its last two days).
        </p>
      )}
      {plans.stripe_enabled && !canPay && (
        <p className="muted hint">Only admins and the billing owner can choose the plan.</p>
      )}
      {checkout.isError && <p className="field-error">{errorMessage(checkout.error)}</p>}
      {portal.isError && <p className="field-error">{errorMessage(portal.error)}</p>}
    </>
  )
}

function cardLabel(m: { type: string; brand: string | null; last4: string | null }) {
  const brand = m.brand ? m.brand[0].toUpperCase() + m.brand.slice(1) : m.type.replace(/_/g, ' ')
  return m.last4 ? `${brand} •••• ${m.last4}` : brand
}

/** Payment methods: the cards (and other methods) on file, the default marked, added through Stripe Checkout. */
function PaymentMethods({ org }: { org: string }) {
  const q = usePaymentMethods(org)
  const add = useAddPaymentMethod(org)
  const makeDefault = useMakeDefaultMethod(org)
  const remove = useRemoveMethod(org)
  const [confirming, setConfirming] = useState<string | null>(null)
  if (!q.data) return <QueryState error={q.error} isPending={q.isPending} />
  const methods = q.data.methods
  return (
    <section>
      <div className="section-head">
        <h2>Payment methods</h2>
        <Button size="sm" variant="primary" loading={add.isPending} onClick={() => add.mutate()}>
          Add payment method
        </Button>
      </div>
      {add.isError && <p className="field-error">{errorMessage(add.error)}</p>}
      {(makeDefault.isError || remove.isError) && (
        <p className="field-error">{errorMessage(makeDefault.error ?? remove.error)}</p>
      )}
      {methods.length === 0 ? (
        <p className="muted">No payment methods.</p>
      ) : (
        <div className="table-wrap">
          <table className="tbl">
            <tbody>
              {methods.map((m) => (
                <tr key={m.id}>
                  <td>
                    {cardLabel(m)} {m.default && <Pill tone="accent">default</Pill>}
                  </td>
                  <td className="muted mono nowrap">
                    {m.exp_month && m.exp_year ? `${String(m.exp_month).padStart(2, '0')}/${String(m.exp_year).slice(-2)}` : ''}
                  </td>
                  <td className="num nowrap">
                    {!m.default && (
                      <Button size="sm" variant="ghost" loading={makeDefault.isPending && makeDefault.variables === m.id} onClick={() => makeDefault.mutate(m.id)}>
                        Make default
                      </Button>
                    )}
                    {confirming === m.id ? (
                      <>
                        <Button size="sm" variant="danger" loading={remove.isPending} onClick={() => remove.mutate(m.id, { onSettled: () => setConfirming(null) })}>
                          Remove
                        </Button>
                        <Button size="sm" variant="ghost" onClick={() => setConfirming(null)}>
                          Cancel
                        </Button>
                      </>
                    ) : (
                      <Button size="sm" variant="ghost" onClick={() => setConfirming(m.id)}>
                        Remove
                      </Button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  )
}

const invoiceStatus: Record<string, { label: string; tone?: 'added' | 'changed' | 'removed' }> = {
  paid: { label: 'paid', tone: 'added' },
  open: { label: 'open', tone: 'changed' },
  void: { label: 'void' },
  uncollectible: { label: 'uncollectible', tone: 'removed' },
}

/** Invoices: every Stripe invoice, newest first, with its PDF and Stripe's page (where an open one is paid). */
function Invoices({ org }: { org: string }) {
  const q = useInvoices(org)
  if (!q.data) return <QueryState error={q.error} isPending={q.isPending} />
  const invoices = q.data.pages.flatMap((p) => p.invoices)
  return (
    <section>
      <div className="section-head">
        <h2>Invoices</h2>
      </div>
      {invoices.length === 0 ? (
        <p className="muted">No invoices yet.</p>
      ) : (
        <div className="table-wrap">
          <table className="tbl">
            <thead>
              <tr>
                <th>Date</th>
                <th className="hide-sm">Number</th>
                <th>Description</th>
                <th className="num">Amount</th>
                <th>Status</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {invoices.map((i) => {
                const st = invoiceStatus[i.status] ?? { label: i.status }
                return (
                  <tr key={i.id}>
                    <td className="nowrap">{fullDate(new Date(i.created * 1000).toISOString())}</td>
                    <td className="hide-sm mono muted">{i.number}</td>
                    <td>{i.description}</td>
                    <td className="num mono nowrap">{money(i.total, i.currency)}</td>
                    <td>
                      <Pill tone={st.tone}>{st.label}</Pill>
                    </td>
                    <td className="num nowrap">
                      {i.status === 'open' && i.url && (
                        <a className="btn btn-primary btn-sm" href={i.url}>
                          Pay
                        </a>
                      )}{' '}
                      {i.pdf && <a href={i.pdf}>PDF</a>}{' '}
                      {i.url && i.status !== 'open' && <a href={i.url}>View</a>}
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      )}
      {q.hasNextPage && (
        <Button size="sm" loading={q.isFetchingNextPage} onClick={() => q.fetchNextPage()}>
          More
        </Button>
      )}
    </section>
  )
}

/** Where billing emails go: an address of its own, or (empty) the organization's billing owner. */
function BillingEmail({ org, current }: { org: string; current: string | null }) {
  const save = useBillingEmail(org)
  const [value, setValue] = useState(current ?? '')
  return (
    <section>
      <div className="section-head">
        <h2>
          Billing email{' '}
          <Help label="About the billing email">
            Failed payments and plan changes go here instead of to the billing owner. Leave it empty to send them to the
            billing owner.
          </Help>
        </h2>
      </div>
      <form
        className="input-row"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate(value.trim())
        }}
      >
        <label htmlFor="billing-email" className="sr-only">
          Billing email
        </label>
        <input
          id="billing-email"
          className="input"
          type="email"
          placeholder="The billing owner"
          value={value}
          onChange={(e) => setValue(e.target.value)}
        />
        <Button type="submit" disabled={value.trim() === (current ?? '')} loading={save.isPending}>
          Save
        </Button>
      </form>
      {save.isError && <p className="field-error">{errorMessage(save.error)}</p>}
    </section>
  )
}
