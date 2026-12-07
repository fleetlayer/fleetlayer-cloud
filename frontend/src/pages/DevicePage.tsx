import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { WarningIcon } from '@phosphor-icons/react'
import { ApiError, errorMessage, get, post } from '../api/client'
import { Button } from '../components/ui'
import { fullDate } from '../lib/format'

/** A sign-in waiting for approval, as the server describes it: its fixed label and warning come first, and the name
 * the request sent (`client`) is only a detail, since whoever asked chose it (sc-10759). */
export interface DeviceRequest {
  label: string
  warning: string
  requested_from: string | null
  requested_at: string
  client: string
}

/** What a waiting sign-in shows before the buttons: the server's label and warning, where and when it was asked for,
 * the code, and the name it gave itself, plainly. */
export function DeviceRequestDetails({
  request,
  code,
  fromLink = false,
}: {
  request: DeviceRequest
  code: string
  fromLink?: boolean
}) {
  return (
    <>
      <h2>{request.label}</h2>
      <div className="notice" data-tone="removed" role="alert">
        <WarningIcon size={18} weight="bold" aria-hidden />
        <div>{request.warning}</div>
      </div>
      <dl className="device-facts">
        <dt>Code</dt>
        <dd className="mono">{code}</dd>
        <dt>Asked for</dt>
        <dd>{fullDate(request.requested_at)}</dd>
        <dt>From</dt>
        <dd className="mono">{request.requested_from ?? 'an unknown address'}</dd>
        <dt>Calls itself</dt>
        <dd>
          “{request.client}” <span className="muted">(whoever asked chose this name)</span>
        </dd>
      </dl>
      {fromLink && (
        <p>
          <strong>This code came in a link.</strong> If someone sent you the link, deny it: only your own terminal opens
          it.
        </p>
      )}
      <p className="muted">Approve only if the terminal in front of you shows the same code.</p>
    </>
  )
}

/** Where `fleetlayer login` sends people: confirm the code the CLI shows, then approve or deny it. */
export function DevicePage() {
  const fromLink = new URLSearchParams(window.location.search).get('code') ?? ''
  const [typed, setTyped] = useState(fromLink)
  const [code, setCode] = useState(fromLink)
  const pending = useQuery({
    queryKey: ['device', code],
    queryFn: () => get<DeviceRequest>(`/api/ui/device/${encodeURIComponent(code)}`),
    enabled: code.length > 0,
    retry: false,
  })
  const decide = useMutation({
    mutationFn: (approve: boolean) => post(`/api/ui/device/${encodeURIComponent(code)}`, { approve }),
  })

  return (
    <div className="page page-narrow">
      <div className="page-head">
        <h1>Sign in the CLI</h1>
      </div>
      {decide.isSuccess ? (
        <section className="panel" role="status">
          <h2>{decide.variables ? 'Signed in.' : 'Denied.'}</h2>
          <p className="muted">{decide.variables ? 'You can go back to the terminal.' : 'The CLI wasn’t signed in.'}</p>
        </section>
      ) : pending.data ? (
        <section className="panel">
          <DeviceRequestDetails request={pending.data} code={code} fromLink={fromLink !== '' && code === fromLink} />
          {decide.isError && <p className="field-error">{errorMessage(decide.error)}</p>}
          <div className="device-actions">
            <Button variant="ghost" disabled={decide.isPending} onClick={() => decide.mutate(false)}>
              Deny
            </Button>
            <Button variant="primary" loading={decide.isPending} onClick={() => decide.mutate(true)}>
              Approve
            </Button>
          </div>
        </section>
      ) : (
        <form
          className="panel"
          onSubmit={(e) => {
            e.preventDefault()
            setCode(typed.trim())
          }}
        >
          <label htmlFor="device-code">The code the terminal shows</label>
          <div className="input-row">
            <input
              id="device-code"
              className="input mono"
              placeholder="ABCD-EFGH"
              autoComplete="off"
              value={typed}
              onChange={(e) => setTyped(e.target.value)}
            />
            <Button type="submit" variant="primary" loading={pending.isFetching}>
              Continue
            </Button>
          </div>
          {pending.isError && (
            <p className="field-error">
              {pending.error instanceof ApiError && pending.error.status === 404
                ? 'No sign-in is waiting for that code. It may have expired: run fleetlayer login again.'
                : errorMessage(pending.error)}
            </p>
          )}
        </form>
      )}
    </div>
  )
}
