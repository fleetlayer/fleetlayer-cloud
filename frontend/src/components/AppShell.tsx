// From VisualCI (Apache-2.0), changed: no project, build or snapshot crumbs, demo banner or public projects.
import { useEffect, useRef, type MouseEvent, type ReactNode } from 'react'
import { Link, Outlet, useNavigate, useParams } from '@tanstack/react-router'
import {
  ChatTextIcon,
  CreditCardIcon,
  KeyIcon,
  ListChecksIcon,
  MonitorIcon,
  MoonIcon,
  PaperPlaneTiltIcon,
  SignOutIcon,
  SunIcon,
  UsersIcon,
} from '@phosphor-icons/react'
import { invitationGone, useInvitationAnswer, useLogout, useMe } from '../api/hooks'
import { errorMessage } from '../api/client'
import { useTheme, type ThemePref } from '../lib/theme'
import { Avatar, Button, ErrorBox, Spinner } from './ui'
import { Logo } from './Logo'
import { SignIn } from './SignIn'
import { TermsGate } from './TermsGate'

const nextTheme: Record<ThemePref, ThemePref> = { system: 'light', light: 'dark', dark: 'system' }

function ThemeToggle() {
  const [pref, setPref] = useTheme()
  const Icon = pref === 'light' ? SunIcon : pref === 'dark' ? MoonIcon : MonitorIcon
  return (
    <button
      type="button"
      className="icon-btn"
      onClick={() => setPref(nextTheme[pref])}
      title={`Theme: ${pref}. Switch to ${nextTheme[pref]}`}
      aria-label={`Theme: ${pref}. Switch to ${nextTheme[pref]}`}
    >
      <Icon size={17} />
    </button>
  )
}

/** The organization whose billing the menu's Billing link opens: the one on screen, else the last one visited, else
 * the first one this person administers. Only admins get the link (billing is theirs). */
function billingOrg(
  me: NonNullable<ReturnType<typeof useMe>['data']>,
  current: string | undefined,
): string | undefined {
  const admin = (slug: string | null | undefined) =>
    slug ? me.organizations.find((o) => o.slug === slug && o.role === 'admin')?.slug : undefined
  let last: string | null = null
  try {
    last = window.localStorage.getItem('fleetlayer-last-org')
  } catch {
    // Storage blocked: fall through.
  }
  return admin(current) ?? admin(last) ?? me.organizations.find((o) => o.role === 'admin')?.slug
}

export function UserMenu() {
  const me = useMe().data
  const logout = useLogout()
  const { org: current } = useParams({ strict: false }) as { org?: string }
  useEffect(() => {
    if (!current) return
    try {
      window.localStorage.setItem('fleetlayer-last-org', current)
    } catch {
      // Storage blocked: the menu falls back to the first organization.
    }
  }, [current])
  const menu = useRef<HTMLDetailsElement>(null)
  if (!me) return null
  const billing = billingOrg(me, current)
  // Any item closes the menu, including a link to the page already open (which doesn't navigate).
  const close = (e: MouseEvent) => {
    if ((e.target as Element).closest('.menu-item')) menu.current?.removeAttribute('open')
  }
  return (
    // oxlint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-noninteractive-element-interactions -- delegated: each item inside is a real link or button with its own keyboard handling, and this only closes the menu after one was used
    <details className="menu" ref={menu} onClick={close}>
      <summary aria-label="Account">
        <Avatar name={me.user.name || me.user.email} url={me.user.avatar_url} />
      </summary>
      <div className="menu-panel">
        <div className="menu-who">
          <strong>{me.user.name}</strong>
          <span className="muted">{me.user.login ? `@${me.user.login}` : me.user.email}</span>
        </div>
        {me.organizations.length > 0 && (
          <div className="menu-section">
            {me.organizations.map((o) => (
              <Link key={o.slug} to="/$org" params={{ org: o.slug }} className="menu-item">
                {o.name}
              </Link>
            ))}
            <Link to="/" search={{ all: true }} className="menu-item muted">
              All organizations
            </Link>
          </div>
        )}
        <Link to="/account" className="menu-item">
          <KeyIcon size={15} aria-hidden /> Account and tokens
        </Link>
        {billing && (
          <Link to="/$org/billing" params={{ org: billing }} className="menu-item">
            <CreditCardIcon size={15} aria-hidden /> Billing
          </Link>
        )}
        <Link to="/account/ask" className="menu-item">
          <PaperPlaneTiltIcon size={15} aria-hidden /> Ask for something
        </Link>
        {me.staff && (
          <>
            <Link to="/staff" className="menu-item">
              <UsersIcon size={15} aria-hidden /> Sign-ups (staff)
            </Link>
            <Link to="/staff/waitlist" className="menu-item">
              <ListChecksIcon size={15} aria-hidden /> Waitlist (staff)
            </Link>
            <Link to="/staff/feedback" className="menu-item">
              <ChatTextIcon size={15} aria-hidden /> Feedback (staff)
            </Link>
          </>
        )}
        <button type="button" className="menu-item" onClick={() => logout.mutate()}>
          <SignOutIcon size={15} aria-hidden /> Sign out
        </button>
      </div>
    </details>
  )
}

function Crumbs() {
  const p = useParams({ strict: false }) as { org?: string }
  if (!p.org) return null
  return (
    <nav className="crumbs" aria-label="Breadcrumb">
      <span className="crumb">
        <span className="crumb-sep" aria-hidden>
          /
        </span>
        <Link to="/$org" params={{ org: p.org }} activeOptions={{ exact: true }}>
          {p.org}
        </Link>
      </span>
    </nav>
  )
}

export function AppShell({ children }: { children: ReactNode }) {
  return (
    <div className="app">
      <header className="topbar">
        <Logo />
        <Crumbs />
        <div className="topbar-end">
          <ThemeToggle />
          <UserMenu />
        </div>
      </header>
      <InvitationsBanner />
      <main className="app-main">{children}</main>
    </div>
  )
}

const roleWords: Record<string, string> = { admin: 'an admin', member: 'a member', read: 'a read-only member' }

/** Invitations waiting for the signed-in person: nobody joins an organization without saying so. */
function InvitationsBanner() {
  const me = useMe().data
  const answer = useInvitationAnswer()
  const navigate = useNavigate()
  const invitations = me?.invitations ?? []
  const gone = answer.isError && invitationGone(answer.error)
  if (!invitations.length && !gone) return null
  return (
    <div className="invitations-banner" role="region" aria-label="Invitations">
      {invitations.map((i) => {
        const busy = answer.isPending && answer.variables?.id === i.id
        return (
          <div key={i.id} className="invitation">
            <span>
              {i.invited_by ? <strong>{i.invited_by}</strong> : 'Someone'} invited you to join{' '}
              <strong>{i.organization.name}</strong> as {roleWords[i.role] ?? i.role}.
            </span>
            <span className="invitation-actions">
              <Button
                size="sm"
                variant="secondary"
                disabled={busy}
                onClick={() => answer.mutate({ id: i.id, answer: 'decline' })}
              >
                Decline
              </Button>
              <Button
                size="sm"
                variant="primary"
                loading={busy && answer.variables?.answer === 'accept'}
                disabled={busy}
                onClick={() =>
                  answer.mutate(
                    { id: i.id, answer: 'accept' },
                    { onSuccess: () => navigate({ to: '/$org', params: { org: i.organization.slug } }) },
                  )
                }
              >
                Accept
              </Button>
            </span>
          </div>
        )
      })}
      {gone && (
        <p className="notice" role="status" data-tone="changed">
          That invitation was withdrawn, or it expired.
        </p>
      )}
      {answer.isError && !gone && <span className="field-error">{errorMessage(answer.error)}</span>}
    </div>
  )
}

export function AppGate() {
  const me = useMe()
  if (me.isPending) {
    return (
      <div className="splash">
        <Spinner />
      </div>
    )
  }
  if (me.isError) {
    return (
      <div className="gate">
        <ErrorBox error={me.error} title="Couldn’t reach the server" />
      </div>
    )
  }
  if (!me.data) {
    return (
      <div className="gate">
        <Logo />
        <h1>Sign in to continue</h1>
        <p className="muted">You need to be signed in to see this page.</p>
        <SignIn compact returnTo={window.location.pathname + window.location.search} />
      </div>
    )
  }
  if (me.data.terms && !me.data.terms.accepted) return <TermsGate terms={me.data.terms} />
  return (
    <AppShell>
      <Outlet />
    </AppShell>
  )
}

export function NotFound() {
  return (
    <div className="gate">
      <Logo />
      <h1>Page not found</h1>
      <p className="muted">There’s nothing at this address, or you don’t have access to it.</p>
      <Link to="/" className="btn btn-secondary">
        Go to your organizations
      </Link>
    </div>
  )
}
