import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { errorMessage, request } from '../api/client'
import { Button } from './ui'

/** The account page's last section: delete the account once its address is typed again, or what's in the way (an
 * organization it's the billing owner or only admin of, or one that would go with it but can't). */
export function DeleteAccount({ email, blocked }: { email: string; blocked: string[] }) {
  const qc = useQueryClient()
  const remove = useMutation({
    mutationFn: (confirm: string) => request('DELETE', '/api/ui/me', { confirm }),
    // Signed out: a full navigation to `/`, as signing out does
    onSuccess: () => {
      qc.clear()
      window.location.assign('/')
    },
  })
  const [typed, setTyped] = useState('')
  const matches = typed.trim().toLowerCase() === email.toLowerCase()
  return (
    <section aria-labelledby="account-delete">
      <div className="section-head">
        <h2 id="account-delete">Delete your account</h2>
      </div>
      {blocked.length > 0 ? (
        <>
          <p className="muted">Not yet:</p>
          <ul className="muted">
            {blocked.map((why) => (
              <li key={why}>{why}</li>
            ))}
          </ul>
        </>
      ) : (
        <>
          <p className="muted">
            You leave your organizations, and those only you belong to are deleted with it. Your sign-ins and tokens
            stop working at once, and what’s left of the account is erased after 30 days. This can’t be undone.
          </p>
          <form
            className="input-row wrap"
            onSubmit={(e) => {
              e.preventDefault()
              remove.mutate(typed.trim())
            }}
          >
            <label htmlFor="account-delete-confirm">
              Type <span className="mono">{email}</span> to confirm
            </label>
            <input
              id="account-delete-confirm"
              className="input"
              value={typed}
              onChange={(e) => setTyped(e.target.value)}
              autoComplete="off"
            />
            <Button type="submit" variant="danger" disabled={!matches} loading={remove.isPending}>
              Delete account
            </Button>
          </form>
          {remove.error && (
            <p className="field-error" role="alert">
              {errorMessage(remove.error)}
            </p>
          )}
        </>
      )}
    </section>
  )
}
