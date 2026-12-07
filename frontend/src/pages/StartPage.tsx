// Getting started (sc-9535): where an organization's control plane runs. Hosted asks for a plane at
// `<name>.fleetlayer.cloud`; self-hosted points at the guide. Only while the server has FLEETLAYER_ONBOARDING on.
import { Link, getRouteApi, useNavigate } from '@tanstack/react-router'
import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useId, useState } from 'react'
import { ApiError, errorMessage } from '../api/client'
import { useCreatePlane, useOrg, usePlaneChoice, usePlaneName, usePlanes } from '../api/hooks'
import type { Planes } from '../api/types'
import { QueryState } from '../components/QueryState'
import { PlaneCard } from '../components/PlaneCard'
import { Button, Field } from '../components/ui'

const route = getRouteApi('/_app/$org/start')

const SELF_HOSTED_GUIDE = 'https://fleetlayer.ai/docs/getting-started/'

/** What someone types, as a plane's name could be: lowercase, spaces and dots as dashes. */
const tidy = (s: string) => s.toLowerCase().replace(/[\s._]+/g, '-')

function useSettled<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value)
  useEffect(() => {
    const t = setTimeout(() => setSettled(value), ms)
    return () => clearTimeout(t)
  }, [value, ms])
  return settled
}

export function StartPage() {
  const { org } = route.useParams()
  const o = useOrg(org)
  const q = usePlanes(org)
  if (!o.data || q.data === undefined)
    return <QueryState error={o.error ?? q.error} isPending={o.isPending || q.isPending} />
  // Onboarding is off on this server: the page isn't there.
  if (q.data === null) return <QueryState error={new ApiError(404, 'Not found', null)} isPending={false} />
  const plane = q.data.planes[0]

  return (
    <div className="page page-narrow">
      <div className="page-head">
        <div>
          <h1>Where should your control plane run?</h1>
          <p className="muted">
            The control plane is where {o.data.name}’s machines, agent sessions and approvals meet. It holds no
            passwords or keys: those stay on your machines.
          </p>
        </div>
      </div>
      {plane ? (
        <PlaneCard plane={plane} open={q.data.hosted_open} />
      ) : q.data.self_hosted ? (
        <SelfHosted org={org} canChange={q.data.can_create} />
      ) : q.data.can_create ? (
        <Choose org={org} planes={q.data} />
      ) : (
        <div className="notice">An admin of {o.data.name} chooses where its control plane runs.</div>
      )}
      <p className="muted">
        <Link to="/$org" params={{ org }}>
          Back to {o.data.name}
        </Link>
      </p>
    </div>
  )
}

/** The organization runs its own plane: the guide, and for admins a way back to hosted. */
function SelfHosted({ org, canChange }: { org: string; canChange: boolean }) {
  const choice = usePlaneChoice(org)
  return (
    <div className="panel">
      <h2>You run your own control plane</h2>
      <p className="muted">The getting-started guide covers installing it, connecting machines and moving it later.</p>
      <div className="form-actions">
        <a className="btn btn-secondary" href={SELF_HOSTED_GUIDE}>
          Open the guide
        </a>
        {canChange && (
          <Button variant="ghost" loading={choice.isPending} onClick={() => choice.mutate(false)}>
            Choose hosted instead
          </Button>
        )}
      </div>
      {choice.error != null && (
        <div className="field-error" role="alert">
          {errorMessage(choice.error)}
        </div>
      )}
    </div>
  )
}

function Choose({ org, planes }: { org: string; planes: Planes }) {
  const id = useId()
  const [kind, setKind] = useState<'hosted' | 'self'>('hosted')
  const choice = usePlaneChoice(org)
  const navigate = useNavigate()
  return (
    <>
      <div className="radio-cards plane-kinds" role="radiogroup" aria-label="Where it runs">
        <label className="radio-card" data-checked={kind === 'hosted' ? '' : undefined}>
          <input type="radio" name={`${id}-kind`} checked={kind === 'hosted'} onChange={() => setKind('hosted')} />
          <strong>Hosted</strong>
          <span className="muted">We run it for you, at an address of its own.</span>
        </label>
        <label className="radio-card" data-checked={kind === 'self' ? '' : undefined}>
          <input type="radio" name={`${id}-kind`} checked={kind === 'self'} onChange={() => setKind('self')} />
          <strong>Self-hosted</strong>
          <span className="muted">You run it on your own machine or server, from the open-source release.</span>
        </label>
      </div>
      {kind === 'hosted' ? (
        <HostedForm org={org} planes={planes} />
      ) : (
        <div className="panel">
          <h2>Run it yourself</h2>
          <p className="muted">
            Fleetlayer is open source. The getting-started guide installs the control plane and a first machine in a few
            commands. Choose “I run my own” and we stop offering a hosted plane; you can change it here later.
          </p>
          <div className="form-actions">
            <a className="btn btn-secondary" href={SELF_HOSTED_GUIDE}>
              Open the guide
            </a>
            <Button
              variant="primary"
              loading={choice.isPending}
              onClick={() => choice.mutate(true, { onSuccess: () => navigate({ to: '/$org', params: { org } }) })}
            >
              I run my own
            </Button>
          </div>
          {choice.error != null && (
            <div className="field-error" role="alert">
              {errorMessage(choice.error)}
            </div>
          )}
        </div>
      )}
    </>
  )
}

function HostedForm({ org, planes }: { org: string; planes: Planes }) {
  const create = useCreatePlane(org)
  const qc = useQueryClient()
  const [name, setName] = useState('')
  const settled = useSettled(name, 300)
  const check = usePlaneName(settled)
  const region = planes.regions[0]
  const current = settled === name && check.data && !check.isFetching ? check.data : null
  const problem = name && current && !current.available ? current.problem : null

  return (
    <form
      className="panel plane-form"
      onSubmit={(e) => {
        e.preventDefault()
        if (name && region)
          create.mutate(
            { name, region: region.key },
            // Taken meanwhile by another organization: check the name again rather than keep saying it's free.
            { onError: () => qc.invalidateQueries({ queryKey: ['plane-name', name] }) },
          )
      }}
    >
      <Field label="Name" htmlFor="plane-name" error={problem}>
        <div className="plane-address">
          <input
            id="plane-name"
            className="input mono"
            required
            autoFocus
            autoComplete="off"
            spellCheck={false}
            maxLength={40}
            placeholder="my-team"
            value={name}
            onChange={(e) => setName(tidy(e.target.value))}
            aria-describedby="plane-name-hint"
          />
          <span className="mono muted">.{planes.domain}</span>
        </div>
        {!problem && (
          <div className="hint" aria-live="polite">
            {current?.available ? 'Available.' : 'Its address. Lowercase letters, digits and dashes.'}
          </div>
        )}
        {/* sc-10760: a certificate for each address goes into public certificate transparency logs */}
        <div className="hint" id="plane-name-hint">
          The name is public: every address gets a certificate, and certificates are listed in public logs. Don’t put
          anything private in it.
        </div>
      </Field>
      {region && (
        <div className="field">
          <span className="field-label">
            <span className="plane-label">Region</span>
          </span>
          <span>{region.label}</span>
        </div>
      )}
      <div className="notice">
        {planes.hosted_open
          ? 'This keeps the name for your organization, and your plane starts at that address within a few minutes.'
          : 'Hosted planes aren’t running yet. This keeps the name for your organization, and your plane starts at that address when they open.'}
      </div>
      {create.error != null && (
        <div className="field-error" role="alert">
          {errorMessage(create.error)}
          {create.error instanceof ApiError && create.error.status === 402 && (
            <>
              {' '}
              <Link to="/$org/billing" params={{ org }}>
                Choose a plan
              </Link>
            </>
          )}
        </div>
      )}
      <div className="form-actions">
        <Button type="submit" variant="primary" loading={create.isPending} disabled={!current?.available}>
          Keep this name
        </Button>
      </div>
    </form>
  )
}
