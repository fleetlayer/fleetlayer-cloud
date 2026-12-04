// From VisualCI (Apache-2.0), changed: no MCP server, connected apps or account linking; tokens are `flc_…`.
import { forgeLabel } from '../lib/forges'
import { useState } from 'react'
import { TrashIcon } from '@phosphor-icons/react'
import {
  useCreateUserToken,
  useDeleteUserToken,
  useMe,
  useUpdateNotifications,
  useUserTokens,
} from '../api/hooks'
import { errorMessage } from '../api/client'
import type { Notifications, Token } from '../api/types'
import { QueryState } from '../components/QueryState'
import { Button, CopyButton, Help } from '../components/ui'
import { fullDate, timeAgo } from '../lib/format'

/** The signed-in user's account: sign-in accounts, personal access tokens (`flc_…`) for the API and scripts, and
 * notification emails. */
export function AccountPage() {
  const me = useMe().data
  const q = useUserTokens()
  const create = useCreateUserToken()
  const [name, setName] = useState('')
  const [created, setCreated] = useState<string | null>(null)

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>Account</h1>
          {me && (
            <p className="muted">
              Signed in as {me.user.login ? `@${me.user.login}` : me.user.email}
            </p>
          )}
        </div>
      </div>

      <div className="tokens">
        {me && (
          <section>
            <div className="section-head">
              <h2>
                Sign-in accounts
              </h2>
            </div>
            {me.user.identities.length === 0 ? (
              <p className="muted">None linked. You signed in with {me.user.email}.</p>
            ) : (
              <div className="table-wrap">
                <table className="tbl">
                  <tbody>
                    {me.user.identities.map((i) => (
                      <tr key={`${i.forge}:${i.login}`}>
                        <td className="mono">@{i.login}</td>
                        <td className="muted">{forgeLabel(i.forge)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        )}

        <section className="panel">
          <h2>
            Create a personal access token{' '}
            <Help>Lets an agent or script do what you can here, in every organization, except billing.</Help>
          </h2>
          <form
            className="input-row"
            onSubmit={(e) => {
              e.preventDefault()
              create.mutate(name.trim() || 'Script', {
                onSuccess: ({ token }) => {
                  setCreated(token)
                  setName('')
                },
              })
            }}
          >
            <label htmlFor="user-token-name" className="sr-only">
              Token name
            </label>
            <input
              id="user-token-name"
              className="input"
              placeholder="Deploy script"
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
            <Button type="submit" variant="primary" loading={create.isPending}>
              Create token
            </Button>
          </form>
          {create.isError && <p className="field-error">{errorMessage(create.error)}</p>}
          {created && (
            <div className="token-once" role="status">
              <div className="token-once-head">
                <strong>Copy this token now.</strong>
                <span className="muted">It won’t be shown again.</span>
              </div>
              <div className="token-value">
                <code className="mono">{created}</code>
                <CopyButton text={created} />
              </div>
            </div>
          )}
        </section>

        <section>
          <div className="section-head">
            <h2>Personal tokens</h2>
          </div>
          {!q.data ? (
            <QueryState error={q.error} isPending={q.isPending} />
          ) : (
            <TokenTable tokens={q.data.tokens} />
          )}
        </section>

        {me && <NotificationSettings notifications={me.notifications} />}
      </div>
    </div>
  )
}

function TokenTable({ tokens }: { tokens: Token[] }) {
  const remove = useDeleteUserToken()
  const [confirming, setConfirming] = useState<number | null>(null)
  return tokens.length === 0 ? (
    <p className="muted">No tokens yet.</p>
  ) : (
    <div className="table-wrap">
      <table className="tbl">
        <thead>
          <tr>
            <th>Name</th>
            <th>Token</th>
            <th className="hide-sm">Last used</th>
            <th className="hide-sm">Created</th>
            <th className="num">
              <span className="sr-only">Actions</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {tokens.map((t) => (
            <tr key={t.id}>
              <td>{t.name}</td>
              <td className="mono muted">{t.prefix}…</td>
              <td className="hide-sm muted">{timeAgo(t.last_used_at)}</td>
              <td className="hide-sm muted" title={fullDate(t.created_at)}>
                {timeAgo(t.created_at)}
              </td>
              <td className="num">
                {confirming === t.id ? (
                  <span className="confirm">
                    <Button
                      size="sm"
                      variant="danger"
                      loading={remove.isPending}
                      onClick={() => remove.mutate(t.id, { onSuccess: () => setConfirming(null) })}
                    >
                      Delete token
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => setConfirming(null)}>
                      Keep
                    </Button>
                  </span>
                ) : (
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={`Delete ${t.name}`}
                    onClick={() => setConfirming(t.id)}
                  >
                    <TrashIcon size={14} /> Delete
                  </Button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

/** The emails a person can turn off. Security emails, billing problems and running out of credits always go. */
function NotificationSettings({ notifications }: { notifications: Notifications }) {
  const update = useUpdateNotifications()
  const items: { key: keyof Notifications; label: string }[] = [
    { key: 'low_credits', label: 'Low credits (80% and 95% used)' },
    { key: 'receipts', label: 'Credit packs bought automatically, and plan changes' },
  ]
  return (
    <section>
      <div className="section-head">
        <h2>
          Notifications{' '}
          <Help label="About notification emails">
            For organizations you administer. Security emails, failed payments and running out of credits always go.
          </Help>
        </h2>
      </div>
      <div className="check-list">
      {items.map((i) => (
        <label className="check" key={i.key}>
          <input
            type="checkbox"
            checked={notifications[i.key]}
            disabled={update.isPending}
            onChange={(e) => update.mutate({ [i.key]: e.target.checked })}
          />
          <span>
            <strong>{i.label}</strong>
          </span>
        </label>
      ))}
      </div>
      {update.isError && <p className="field-error">{errorMessage(update.error)}</p>}
    </section>
  )
}
