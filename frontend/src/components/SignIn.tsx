// From VisualCI (Apache-2.0), changed: GitHub and Google, asked of the server, and a sign-in link by email; no site
// "Open app" button.
import { useId, useState } from 'react'
import { GithubLogoIcon, GoogleLogoIcon } from '@phosphor-icons/react'
import { FORGE_LABELS, isForge, type ForgeName } from '../lib/forges'
import { useDevLogin, useProviders } from '../api/hooks'
import { errorMessage } from '../api/client'
import { Button, Skeleton } from './ui'
import { appUrl } from '../lib/hosts'

/** Sign-in with Google or GitHub, a link by email, and (in development) the server's email-only dev login, as
 * `/auth/providers` offers them. `returnTo`: where to land after signing in (a path on the app), such as the /device
 * page with its code. */
export function SignIn({ compact, returnTo }: { compact?: boolean; returnTo?: string }) {
  const providers = useProviders()
  const devLogin = useDevLogin()
  const [email, setEmail] = useState('owner@fleetlayer.test')
  const emailId = useId()
  const linkId = useId()

  if (providers.isPending) return <Skeleton lines={2} height={36} />
  if (providers.isError) return <p className="field-error">Couldn't reach the server to sign in. Is it running?</p>

  const { forges, dev_login } = providers.data
  const linkByEmail = providers.data.email ?? false
  return (
    <div className={compact ? 'signin signin-compact' : 'signin'}>
      {forges.filter(isForge).map((f, i) => (
        <ForgeButton key={f} forge={f} returnTo={returnTo} primary={i === 0} />
      ))}
      {linkByEmail && (
        // A plain form: the server answers with its "check your inbox" page
        <form className="devlogin" method="post" action={appUrl('/auth/email')}>
          {returnTo && <input type="hidden" name="return_to" value={returnTo} />}
          <label htmlFor={linkId}>Or sign in with a link by email</label>
          <div className="input-row">
            <input
              id={linkId}
              className="input"
              name="email"
              type="email"
              required
              autoComplete="email"
              maxLength={254}
            />
            <button type="submit" className={forges.length ? 'btn btn-secondary' : 'btn btn-primary'}>
              Email me a link
            </button>
          </div>
        </form>
      )}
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
      {!forges.length && !dev_login && !linkByEmail && (
        <p className="muted">No sign-in method is configured on this server. Set up GitHub sign-in.</p>
      )}
    </div>
  )
}

const ICONS: Record<ForgeName, typeof GithubLogoIcon> = { github: GithubLogoIcon, google: GoogleLogoIcon }

function ForgeButton({ forge, returnTo, primary }: { forge: ForgeName; returnTo?: string; primary: boolean }) {
  const path = `/auth/${forge}`
  const Icon = ICONS[forge]
  return (
    <a
      className={primary ? 'btn btn-primary btn-lg' : 'btn btn-secondary btn-lg'}
      href={appUrl(returnTo ? `${path}?return_to=${encodeURIComponent(returnTo)}` : path)}
    >
      <Icon size={18} weight="fill" aria-hidden />
      Sign in with {FORGE_LABELS[forge]}
    </a>
  )
}
