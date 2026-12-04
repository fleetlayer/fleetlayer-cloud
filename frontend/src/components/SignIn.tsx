// From VisualCI (Apache-2.0), changed: GitHub only, asked of the server; no site "Open app" button.
import { useId, useState } from 'react'
import { GithubLogoIcon } from '@phosphor-icons/react'
import { FORGE_LABELS, isForge, type ForgeName } from '../lib/forges'
import { useDevLogin, useProviders } from '../api/hooks'
import { errorMessage } from '../api/client'
import { Button, Skeleton } from './ui'
import { appUrl } from '../lib/hosts'

/** Sign-in with GitHub (and, in development, the server's email-only dev login), as `/auth/providers` offers them.
 * `returnTo`: where to land after signing in (a path on the app), such as the /device page with its code. */
export function SignIn({ compact, returnTo }: { compact?: boolean; returnTo?: string }) {
  const providers = useProviders()
  const devLogin = useDevLogin()
  const [email, setEmail] = useState('owner@fleetlayer.test')
  const emailId = useId()

  if (providers.isPending) return <Skeleton lines={2} height={36} />
  if (providers.isError) return <p className="field-error">Couldn't reach the server to sign in. Is it running?</p>

  const { forges, dev_login } = providers.data
  return (
    <div className={compact ? 'signin signin-compact' : 'signin'}>
      {forges.filter(isForge).map((f) => (
        <ForgeButton key={f} forge={f} returnTo={returnTo} />
      ))}
      {dev_login && (
        <form
          className="devlogin"
          onSubmit={(e) => {
            e.preventDefault()
            devLogin.mutate(email.trim())
          }}
        >
          <label htmlFor={emailId}>Development sign-in</label>
          <div className="input-row">
            <input
              id={emailId}
              className="input"
              type="email"
              required
              autoComplete="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
            />
            <Button type="submit" variant={forges.length ? 'secondary' : 'primary'} loading={devLogin.isPending}>
              Sign in
            </Button>
          </div>
          {devLogin.isError && <div className="field-error">{errorMessage(devLogin.error)}</div>}
        </form>
      )}
      {!forges.length && !dev_login && (
        <p className="muted">No sign-in method is configured on this server. Set up GitHub sign-in.</p>
      )}
    </div>
  )
}

function ForgeButton({ forge, returnTo }: { forge: ForgeName; returnTo?: string }) {
  const path = `/auth/${forge}`
  return (
    <a className="btn btn-primary btn-lg" href={appUrl(returnTo ? `${path}?return_to=${encodeURIComponent(returnTo)}` : path)}>
      <GithubLogoIcon size={18} weight="fill" aria-hidden />
      Sign in with {FORGE_LABELS[forge]}
    </a>
  )
}
