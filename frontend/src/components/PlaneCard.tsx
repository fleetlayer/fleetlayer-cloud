// An organization's hosted plane (sc-9535): its address and how far along it is.
import type { Plane, PlaneState } from '../api/types'
import { Pill, type Tone } from './ui'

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
    text: 'It didn’t start. Write to support@fleetlayer.ai and we’ll look into it.',
  },
  suspended: {
    label: 'Stopped',
    tone: 'removed',
    text: 'It’s stopped, with its data kept. Write to support@fleetlayer.ai to start it again.',
  },
}

export function PlaneCard({ plane }: { plane: Plane }) {
  const s = STATES[plane.state]
  return (
    <section className="panel" aria-labelledby="plane-title">
      <div className="section-head">
        <h2 id="plane-title">Control plane</h2>
        <Pill tone={s.tone}>{s.label}</Pill>
      </div>
      <p className="mono plane-host">{plane.address}</p>
      <p className="muted">{s.text}</p>
    </section>
  )
}
