// From VisualCI (Apache-2.0), changed: Fleetlayer's mark and wordmark.
import { Link } from '@tanstack/react-router'

const CELLS: [number, number, boolean][] = [
  [200, 200, true],
  [424, 200, true],
  [648, 200, true],
  [200, 424, true],
  [424, 424, true],
  [648, 424, false],
  [200, 648, true],
  [424, 648, false],
  [648, 648, false],
]

/** Fleetlayer's mark: a 3x3 grid of rounded squares, six cobalt and three pale (as app/src/waitlist.rs draws it). */
export function Mark({ size = 22 }: { size?: number }) {
  return (
    <svg className="mark" width={size} height={size} viewBox="0 0 1024 1024" aria-hidden>
      <rect width="1024" height="1024" rx="224" fill="#f6f7fa" />
      {CELLS.map(([x, y, strong]) => (
        <rect key={`${x}-${y}`} x={x} y={y} width="176" height="176" rx="40" fill={strong ? '#2f5fe0' : '#cfdcfa'} />
      ))}
    </svg>
  )
}

export function Logo() {
  return (
    <Link to="/" className="logo" aria-label="Fleetlayer home">
      <Mark />
      <span>Fleetlayer</span>
    </Link>
  )
}
