import { ApiError, errorMessage } from '../api/client'
import { SignIn } from './SignIn'

/** A delete's error: a sign-in that isn't recent enough (428, sc-10849) offers to sign in again and come back to this
 * page; anything else is shown as it is. */
export function DeleteError({ error }: { error: Error | null }) {
  if (!error) return null
  if (error instanceof ApiError && error.status === 428) {
    return (
      <div className="notice" role="alert">
        <p>For your security, sign in again to delete. It needs a sign-in from the last 10 minutes.</p>
        <SignIn compact returnTo={window.location.pathname} />
      </div>
    )
  }
  return (
    <p className="field-error" role="alert">
      {errorMessage(error)}
    </p>
  )
}
