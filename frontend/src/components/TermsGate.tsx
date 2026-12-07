import { useMutation, useQueryClient } from '@tanstack/react-query'
import { errorMessage, post } from '../api/client'
import type { Terms } from '../api/types'
import { Button } from './ui'
import { Logo } from './Logo'
import { keys } from '../api/hooks'

/** Before the app: the terms, privacy policy and DPA to accept (sc-10775), or, for someone who accepted an earlier
 * version, that they changed and where to read what changed. Accepting also accepts for the organizations they're an
 * admin of. */
export function TermsGate({ terms }: { terms: Terms }) {
  const qc = useQueryClient()
  const accept = useMutation({
    mutationFn: () => post('/api/ui/terms', { version: terms.version }),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.me }),
  })
  const changed = Boolean(terms.accepted_before)
  return (
    <div className="gate">
      <Logo />
      <h1>{changed ? 'Our terms have changed' : 'Before you start'}</h1>
      <p className="muted">
        {changed ? (
          <>
            We’ve updated them since you last accepted.{' '}
            {terms.changes_url && <a href={terms.changes_url}>See what changed</a>}
          </>
        ) : (
          'Please read and accept these to use Fleetlayer.'
        )}
      </p>
      <ul className="terms-links">
        <li>
          <a href={terms.terms_url ?? undefined}>Terms of service</a>
        </li>
        <li>
          <a href={terms.privacy_url ?? undefined}>Privacy policy</a>
        </li>
        <li>
          <a href={terms.dpa_url ?? undefined}>Data processing agreement</a>
        </li>
      </ul>
      <p className="muted">
        Accepting also accepts them for the organizations you’re an admin of. Version {terms.version}.
      </p>
      <Button variant="primary" onClick={() => accept.mutate()} loading={accept.isPending}>
        Accept and continue
      </Button>
      {accept.error && (
        <p className="field-error" role="alert">
          {errorMessage(accept.error)}
        </p>
      )}
    </div>
  )
}
