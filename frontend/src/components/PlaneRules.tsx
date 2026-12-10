// A hosted plane still on Fleetlayer's built-in rules (sc-11257): what those rules let agents do, and the two commands
// that put the owner's own rules in force. The rules line follows the plane's built-in policy and its default asks
// (fleetlayer's `policy::BUILTIN` and `policy::default_ask()`): change it with them. The key log check runs without
// witnesses until hosted planes have some, and says so; it never claims a witness's protection.
import type { Plane } from '../api/types'
import { CopyButton } from './ui'

/** What the built-in rules do, in a line. */
const DEFAULT_RULES =
  'Your plane uses the default rules: your agents can work and message each other on the same machine freely. They ' +
  'ask you before starting, joining or closing a session, before every shared command run, before first using a ' +
  'shared tool or reaching another machine, and every time they read your browser’s cookies.'

/** The key log monitor's first check, which `sign-policy` waits for. */
const keyLogCheck = (address: string) => `fleetlayer plane root key-log check --url https://${address} --no-witnesses`

/** Signing the owner's policy file as the plane's first version. */
const signPolicy = (address: string) =>
  `fleetlayer plane root sign-policy --url https://${address} --policy policy.yaml`

/** Shown while the plane runs, its owner made its fleet key, and it has no rules of its own yet. */
export function needsRules(plane: Plane): boolean {
  return plane.state === 'ready' && !!plane.setup?.has_root && !plane.setup?.own_policy
}

function Command({ text }: { text: string }) {
  return (
    <p className="plane-hooks">
      <span className="mono">{text}</span> <CopyButton text={text} />
    </p>
  )
}

export function PlaneRules({ address }: { address: string }) {
  return (
    <section className="plane-setup" aria-labelledby="plane-rules-title">
      <h3 id="plane-rules-title">Your rules</h3>
      <p>{DEFAULT_RULES}</p>
      <p className="muted">
        To use your own, write them in <span className="mono">policy.yaml</span> (
        <a href="https://fleetlayer.ai/docs/access-control/#the-policy-file">how to write rules</a>) and run these on
        the computer that set the plane up. Each asks for its passphrase.
      </p>
      <ol className="plane-steps">
        <li>
          <p>Check the plane’s key log, so you sign against its real fleet key:</p>
          <Command text={keyLogCheck(address)} />
          <p className="muted">
            It runs without witnesses for now: it checks the log as this plane shows it to you, with no one else
            vouching for it.
          </p>
        </li>
        <li>
          <p>Sign your rules:</p>
          <Command text={signPolicy(address)} />
        </li>
      </ol>
    </section>
  )
}
