import { useId, useState } from 'react'
import { Link, getRouteApi } from '@tanstack/react-router'
import { errorMessage } from '../api/client'
import {
  isLive,
  useAskSupportWindow,
  useCloseSupportWindow,
  useSupportWindow,
  useSupportWindows,
  type SupportWindow,
  type SupportWindows,
  type WindowState,
} from '../api/support'
import { QueryState } from '../components/QueryState'
import { Button, CopyButton, Empty, Field, Pill, TableWrap, type Tone } from '../components/ui'
import { fullDate, timeAgo } from '../lib/format'

const route = getRouteApi('/_app/staff/planes/$id/support')

const TONE: Record<WindowState, Tone> = {
  waiting: 'changed',
  open: 'accent',
  denied: 'removed',
  expired: 'neutral',
  closed: 'neutral',
}

const CLOSED_BY = { owner: 'the owner', staff: 'staff, signed', unsigned: 'staff, unsigned' } as const

/** Staff only (sc-10773): a plane's support access windows. Staff sign an ask on their own machine, paste what the
 * command printed, and an owner approves it in the phone app; the console only relays it, and every ask and close is
 * recorded. The reading itself happens in `fleetlayer support` on the staff member's machine, never here. */
export function StaffSupportPage() {
  const { id } = route.useParams()
  const q = useSupportWindows(id)
  if (!q.data) return <QueryState error={q.error} isPending={q.isPending} />
  const { plane, windows } = q.data
  return (
    <div className="page">
      <div className="page-head">
        <h1>
          Support for <span className="mono">{plane.address}</span>
        </h1>
        <span className="row-actions">
          <Link to="/staff" className="btn btn-secondary btn-sm">
            Sign-ups
          </Link>
        </span>
      </div>
      <p className="muted">
        {plane.organization.name}. A window lets you read this plane’s metadata for up to an hour, once one of its
        owners approves it on their phone. They see your name, the ticket and your reason, and can close it.
      </p>
      <Ask data={q.data} />
      <section>
        <div className="section-head">
          <h2>Windows</h2>
        </div>
        {windows.length === 0 ? (
          <Empty title="No windows asked for on this plane" />
        ) : (
          <TableWrap label="Support windows">
            <table className="tbl">
              <thead>
                <tr>
                  <th>State</th>
                  <th>Ticket</th>
                  <th>Asked by</th>
                  <th className="hide-sm">Reason</th>
                  <th className="num">When</th>
                  <th className="num">
                    <span className="sr-only">Actions</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {windows.map((w) => (
                  <WindowRow key={w.id} plane={plane.id} planeId={plane.plane_id} initial={w} />
                ))}
              </tbody>
            </table>
          </TableWrap>
        )}
      </section>
    </div>
  )
}

/** The command that signs an ask for this plane, and the box its output goes in. */
function Ask({ data }: { data: SupportWindows }) {
  const { plane } = data
  const ask = useAskSupportWindow(plane.id)
  const [signed, setSigned] = useState('')
  const pasteId = useId()
  if (!plane.plane_id) {
    return <p className="muted">The plane isn’t set up yet, so there’s nothing to read.</p>
  }
  const command = `fleetlayer support ask --cell ${plane.name} --plane ${plane.plane_id} --ticket sc-… --minutes 30 --reason "…" --print`
  return (
    <section>
      <div className="section-head">
        <h2>Ask for a window</h2>
      </div>
      <p>
        On your own machine, with your support certificate, run: <span className="mono">{command}</span>{' '}
        <CopyButton text={command} />
      </p>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          ask.mutate(signed, { onSuccess: () => setSigned('') })
        }}
      >
        <Field
          label="What it printed"
          htmlFor={pasteId}
          hint="The certificate and the ask you signed. The plane checks both signatures; this page only passes them on."
          error={ask.error ? errorMessage(ask.error) : null}
        >
          <textarea
            id={pasteId}
            className="input mono"
            value={signed}
            onChange={(e) => setSigned(e.target.value)}
            spellCheck={false}
          />
        </Field>
        <Button type="submit" loading={ask.isPending} disabled={!signed.trim()}>
          Ask the owner
        </Button>
      </form>
      {ask.data && <p className="muted">{decides(ask.data.window)}</p>}
    </section>
  )
}

function decides(w: SupportWindow) {
  return w.decides ? `Waiting: ${w.decides} decides.` : `The window is ${w.state}.`
}

/** One window, followed every few seconds while it waits or is open, with a close for those. */
function WindowRow({ plane, planeId, initial }: { plane: string; planeId: string | null; initial: SupportWindow }) {
  const { data } = useSupportWindow(plane, initial)
  const w = data ?? initial
  const [closing, setClosing] = useState(false)
  const when = w.ends_at && w.state === 'open' ? `until ${fullDate(w.ends_at)}` : timeAgo(w.asked_at)
  return (
    <>
      <tr>
        <td>
          <Pill tone={TONE[w.state]} title={w.closed_by ? `Closed by ${CLOSED_BY[w.closed_by]}` : undefined}>
            {w.state}
          </Pill>
        </td>
        <td className="mono nowrap">{w.ticket}</td>
        <td>
          {w.staff_name}
          {w.agent && <span className="muted"> (agent)</span>}
          <div className="muted mono" title="The key that signed it">
            {w.key_fingerprint}
          </div>
        </td>
        <td className="hide-sm">{w.reason}</td>
        <td className="num muted" title={fullDate(w.asked_at)}>
          {when}
        </td>
        <td className="num">
          {isLive(w) && !closing && (
            <Button size="sm" variant="ghost" onClick={() => setClosing(true)}>
              Close…
            </Button>
          )}
        </td>
      </tr>
      {closing && isLive(w) && (
        <tr>
          <td colSpan={6}>
            <Close plane={plane} planeId={planeId} window={w} onDone={() => setClosing(false)} />
          </td>
        </tr>
      )}
    </>
  )
}

/** Close a window early: signed, as the plane prefers, or unsigned when signing can't wait. */
function Close({
  plane,
  planeId,
  window: w,
  onDone,
}: {
  plane: string
  planeId: string | null
  window: SupportWindow
  onDone: () => void
}) {
  const close = useCloseSupportWindow(plane)
  const [signed, setSigned] = useState('')
  const pasteId = useId()
  const command = `fleetlayer support close --plane ${planeId ?? '…'} --window ${w.id} --print`
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        close.mutate({ id: w.id, signed }, { onSuccess: onDone })
      }}
    >
      <p>
        Run <span className="mono">{command}</span> <CopyButton text={command} />
      </p>
      <Field label="What the close printed" htmlFor={pasteId} error={close.error ? errorMessage(close.error) : null}>
        <textarea
          id={pasteId}
          className="input mono"
          value={signed}
          onChange={(e) => setSigned(e.target.value)}
          spellCheck={false}
        />
      </Field>
      <span className="row-actions">
        <Button
          type="submit"
          size="sm"
          loading={close.isPending && close.variables?.signed !== null}
          disabled={!signed.trim()}
        >
          Close it
        </Button>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          loading={close.isPending && close.variables?.signed === null}
          onClick={() => {
            if (window.confirm('Close it without your signature? The plane records an unsigned close.'))
              close.mutate({ id: w.id, signed: null }, { onSuccess: onDone })
          }}
        >
          Close unsigned
        </Button>
        <Button type="button" size="sm" variant="ghost" onClick={onDone}>
          Cancel
        </Button>
      </span>
    </form>
  )
}
