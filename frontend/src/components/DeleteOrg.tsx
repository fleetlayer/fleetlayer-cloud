import { useState } from 'react'
import { useNavigate } from '@tanstack/react-router'
import { errorMessage } from '../api/client'
import { useDeleteOrg } from '../api/hooks'
import { Button } from './ui'

/** The organization page's last section, for admins: delete it, once its slug is typed again; or why it can't go
 * (someone's own organization, a hosted plane that ran). A live subscription (`plan`) ends with it, at once and with
 * no refund, which it says plainly. */
export function DeleteOrg({
  org,
  name,
  blocked,
  plan = null,
}: {
  org: string
  name: string
  blocked: string | null
  plan?: string | null
}) {
  const remove = useDeleteOrg(org)
  const navigate = useNavigate()
  const [typed, setTyped] = useState('')
  return (
    <section aria-labelledby="org-delete">
      <div className="section-head">
        <h2 id="org-delete">Delete {name}</h2>
      </div>
      {blocked ? (
        <p className="muted">It can’t be deleted: {blocked}.</p>
      ) : (
        <>
          <p className="muted">
            Its members lose access and hear about it, and its pending invitations stop working. This can’t be undone.
          </p>
          {plan && (
            <p className="notice" role="note">
              Its {plan} subscription ends at once, with no refund for the rest of the current period. Whoever gets its
              billing emails is sent a receipt.
            </p>
          )}
          <form
            className="input-row wrap"
            onSubmit={(e) => {
              e.preventDefault()
              remove.mutate(typed.trim(), { onSuccess: () => navigate({ to: '/' }) })
            }}
          >
            <label htmlFor="org-delete-confirm">
              Type <span className="mono">{org}</span> to confirm
            </label>
            <input
              id="org-delete-confirm"
              className="input input-short"
              value={typed}
              onChange={(e) => setTyped(e.target.value)}
              autoComplete="off"
            />
            <Button type="submit" variant="danger" disabled={typed.trim() !== org} loading={remove.isPending}>
              Delete organization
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
