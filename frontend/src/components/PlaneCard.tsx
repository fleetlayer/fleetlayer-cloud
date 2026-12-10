// An organization's hosted plane (sc-9535): its address and how far along it is. Once it runs, its owner sets it up
// from the Fleetlayer app with a setup code an admin gets here (sc-9504); the code is shown once and never kept. A
// running plane shows its public webhook address, for services that send it events (sc-9997), and once it's set up, its
// dashboard, where the owner pairs a browser with the app to sign in (sc-9994: the browser makes its key on the
// dashboard's own address, the only one that can use it).
import { useState } from 'react'
import { QRCodeSVG } from 'qrcode.react'
import type { Plane, PlaneState, SetupCode } from '../api/types'
import { useSetupCode } from '../api/hooks'
import { ApiError } from '../api/client'
import { Button, CopyButton, Pill, type Tone } from './ui'
import { PlaneRules, needsRules } from './PlaneRules'

const STATES: Record<PlaneState, { label: string; tone: Tone; text: string }> = {
  requested: {
    label: 'Name kept',
    tone: 'info',
    text: 'Hosted planes aren’t running yet. Yours starts at this address when they open.',
  },
  creating: { label: 'Starting', tone: 'changed', text: 'It’s starting.' },
  ready: { label: 'Running', tone: 'added', text: 'It’s running.' },
  failed: {
    label: 'Failed',
    tone: 'removed',
    text: 'It failed on our side. Our team has been alerted and is looking into it; write to support@fleetlayer.ai with any questions.',
  },
  suspended: {
    label: 'Stopped',
    tone: 'removed',
    text: 'It’s stopped, with its data kept. Write to support@fleetlayer.ai to start it again.',
  },
}

// Problems on our side that the cells sync noticed (it alerts the team too); a failed plane's own text says so already
const PROBLEMS: Record<NonNullable<Plane['problem']>, string> = {
  slow: 'It’s taking longer than it should to start. Our team has been alerted and is looking into it.',
  lost: 'It isn’t answering because of a problem on our side. Our team has been alerted and is looking into it.',
}

// A kept name on a server where hosted planes start (sc-10922): the cells sync asks for it within a minute
const STARTING = 'We’re starting it now. This page updates when it’s running.'

export function PlaneCard({
  plane,
  org,
  isAdmin = false,
  open = false,
}: {
  plane: Plane
  org?: string
  isAdmin?: boolean
  /** Hosted planes start on this server (`hosted_open`). */
  open?: boolean
}) {
  const s = STATES[plane.state]
  const text = plane.state === 'requested' && open ? STARTING : s.text
  const setUp = plane.setup?.plane_id != null || plane.setup?.has_root
  const waiting = plane.state === 'ready' && !setUp && plane.setup?.waiting_for_owner
  return (
    <section className="panel" aria-labelledby="plane-title">
      <div className="section-head">
        <h2 id="plane-title">Control plane</h2>
        <Pill tone={waiting ? 'info' : s.tone}>{waiting ? 'Waiting for you' : s.label}</Pill>
      </div>
      <p className="mono plane-host">{plane.address}</p>
      {plane.lapse ? (
        <Lapse lapse={plane.lapse} org={org} />
      ) : plane.problem && plane.state !== 'failed' ? (
        <p className="notice" role="status">
          {PROBLEMS[plane.problem]}
        </p>
      ) : waiting ? (
        <SetUp plane={plane} org={org} isAdmin={isAdmin} />
      ) : (
        <p className="muted">{text}</p>
      )}
      {needsRules(plane) && <PlaneRules address={plane.address} />}
      {plane.state === 'ready' && plane.hooks_url && (
        <div className="plane-setup">
          <h3>Webhooks</h3>
          <p className="plane-hooks">
            <span className="mono">{plane.hooks_url}</span> <CopyButton text={plane.hooks_url} />
          </p>
          <p className="muted">Services that send your plane events, such as GitHub or Sentry, send them here.</p>
        </div>
      )}
      {plane.state === 'ready' && setUp && plane.dashboard_url && <Dashboard url={plane.dashboard_url} />}
      {plane.setup?.plane_id && (
        <p className="muted">
          Plane ID <span className="mono">{plane.setup.plane_id}</span>: the Fleetlayer app shows the same one for your
          plane.
        </p>
      )}
      {plane.state === 'ready' && plane.setup?.plane_id && (
        <PlaneLink url={planeUrl(plane)} id={plane.setup.plane_id} />
      )}
    </section>
  )
}

/** The plane's own https address, as its cell publishes it (sc-10918); only a cluster without TLS publishes none, and
 * then its host stands in. */
function planeUrl(plane: Plane): string {
  return (plane.api_url ?? `https://${plane.address}`).replace(/\/+$/, '')
}

/** The running plane's address and ID as a QR code, for a phone to scan: `<api_url>/#plane=<id>`. Only those two,
 * never a setup code: anyone who sees the card may see them. */
function PlaneLink({ url, id }: { url: string; id: string }) {
  const link = `${url}/#plane=${encodeURIComponent(id)}`
  return (
    <div className="plane-setup plane-qr">
      <h3>On your phone</h3>
      <QRCodeSVG value={link} size={144} marginSize={2} title={`QR code for ${link}`} />
      <p className="muted">
        It holds the plane’s address and ID, nothing secret: <span className="mono">{link}</span>
      </p>
    </div>
  )
}

function Dashboard({ url }: { url: string }) {
  const pair = new URL('/_/browser', url).toString()
  return (
    <div className="plane-setup">
      <h3>Dashboard</h3>
      <p className="plane-hooks">
        <a className="mono" href={url} target="_blank" rel="noopener noreferrer">
          {url}
        </a>
      </p>
      <p className="muted">
        It shows your plane’s machines and sessions, and changes nothing. To sign in, pair a browser: the dashboard
        shows a code, and you scan it in the Fleetlayer app under Settings, then Plane root, then Browsers. Check that
        the fingerprint is the same on both.
      </p>
      <a className="btn btn-secondary" href={pair} target="_blank" rel="noopener noreferrer">
        Pair a browser
      </a>
    </div>
  )
}

const day = (iso: string) =>
  new Date(iso).toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' })

// sc-10756: a lapsed organization's plane stops a week after the lapse, keeps its data 30 days, and paying starts it
function Lapse({ lapse, org }: { lapse: NonNullable<Plane['lapse']>; org?: string }) {
  const choose = org ? <a href={`/${org}/billing`}>Choose a plan</a> : 'Choose a plan'
  if (lapse.suspended) {
    return (
      <p className="muted">
        It’s stopped because the organization has no paid plan.{' '}
        {lapse.purge_at
          ? `Its data is kept until ${day(lapse.purge_at)}, then deleted. `
          : 'Its data is kept for now. '}
        {choose} to start it again.
      </p>
    )
  }
  return (
    <p className="notice" role="alert">
      It stops on {lapse.stops_at ? day(lapse.stops_at) : 'a date soon'}: the organization has no paid plan. {choose} to
      keep it running.
    </p>
  )
}

/** The command line's way to set a plane up: it asks for the setup code and writes the recovery kit. */
const rootInit = (url: string) => `fleetlayer plane root init --url ${url} --kit-out fleetlayer-recovery-kit.txt`

function SetUp({ plane, org, isAdmin }: { plane: Plane; org?: string; isAdmin: boolean }) {
  const mutation = useSetupCode(org ?? '', plane.id)
  const [code, setCode] = useState<SetupCode | null>(null)
  if (!isAdmin || !org) {
    return <p className="muted">It’s running and waits to be set up by an admin of the organization.</p>
  }
  const holder = plane.setup?.codes_by
  if (holder && !holder.you) {
    return (
      <p className="muted">
        It’s running and waits for {holder.name}, who asked for it, to set it up: only they can get its setup code.
      </p>
    )
  }
  const error =
    mutation.error instanceof ApiError && mutation.error.status === 409
      ? 'It’s set up already.'
      : mutation.error instanceof ApiError && mutation.error.status === 429
        ? 'You just got one. Wait a few seconds for another.'
        : mutation.error
          ? 'We couldn’t get a setup code just now. Try again in a minute.'
          : null
  return (
    <div className="plane-setup">
      <p>
        It’s running. Set it up with a setup code from here, in the Fleetlayer phone app (open this plane’s address,
        then Settings, then Plane root) or with the{' '}
        <a href="https://fleetlayer.ai/docs/getting-started/">Fleetlayer command line</a> on your computer. Whoever
        enters the code first sets the plane up, so keep it to yourself.
      </p>
      <p className="plane-hooks">
        <span className="mono">{rootInit(planeUrl(plane))}</span> <CopyButton text={rootInit(planeUrl(plane))} />
      </p>
      {code ? (
        <>
          <p className="setup-code">
            <span className="mono">{code.setup_code}</span> <CopyButton text={code.setup_code} />
          </p>
          <p className="muted">
            It works from {code.usable_at.slice(11, 16)} UTC. We don’t keep it: getting another one replaces this one
            within about a minute.
          </p>
        </>
      ) : null}
      <Button
        variant={code ? 'ghost' : 'primary'}
        loading={mutation.isPending}
        onClick={() => mutation.mutate(undefined, { onSuccess: setCode })}
      >
        {code ? 'Get another setup code' : 'Get a setup code'}
      </Button>
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
    </div>
  )
}
