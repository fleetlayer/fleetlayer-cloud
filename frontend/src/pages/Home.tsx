// From VisualCI (Apache-2.0), changed: no landing page; the server shows the waitlist at `/` to visitors without a session.
import { Navigate, getRouteApi } from '@tanstack/react-router'
import { useEffect } from 'react'
import { useMe } from '../api/hooks'
import { AppShell } from '../components/AppShell'
import { Spinner } from '../components/ui'
import { leaveFor } from '../lib/hosts'
import { OrgsPage } from './OrgsPage'

const route = getRouteApi('/')

/**
 * `/` signed in: with one organization, straight to it, replacing this entry so Back doesn't bounce; with several, or
 * `?all=1`, the list. Signed out, the server answers `/` with its waitlist page, so the app only sees that when a
 * session ended while the page was open: it reloads `/` for the server's page.
 */
export function Home() {
  const me = useMe()
  const { all } = route.useSearch()
  const signedOut = !me.isPending && !me.data
  useEffect(() => {
    if (signedOut) leaveFor('/')
  }, [signedOut])
  if (me.isPending || !me.data) {
    return (
      <div className="splash">
        <Spinner />
      </div>
    )
  }
  if (me.data.organizations.length === 1 && !all) {
    return <Navigate to="/$org" params={{ org: me.data.organizations[0].slug }} replace />
  }
  return (
    <AppShell>
      <OrgsPage />
    </AppShell>
  )
}
