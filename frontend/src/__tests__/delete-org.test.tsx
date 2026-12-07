import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render } from '@testing-library/react'

const mutate = vi.fn()
vi.mock('@tanstack/react-router', () => ({ useNavigate: () => vi.fn() }))
vi.mock('../api/hooks', () => ({ useDeleteOrg: () => ({ mutate, isPending: false, error: null }) }))
const { DeleteOrg } = await import('../components/DeleteOrg')
afterEach(() => {
  cleanup()
  mutate.mockReset()
})

describe('deleting an organization', () => {
  it('asks for the slug before it deletes', () => {
    const { getByRole, getByLabelText } = render(<DeleteOrg org="acme" name="Acme" blocked={null} />)
    const button = getByRole('button', { name: 'Delete organization' }) as HTMLButtonElement
    expect(button.disabled).toBe(true)
    fireEvent.change(getByLabelText(/to confirm/), { target: { value: 'acme' } })
    expect(button.disabled).toBe(false)
    fireEvent.click(button)
    expect(mutate).toHaveBeenCalledWith('acme', expect.anything())
  })

  it('says plainly that a subscription ends with it, without a refund', () => {
    const { getByRole } = render(<DeleteOrg org="acme" name="Acme" blocked={null} plan="Team" />)
    expect(getByRole('note').textContent).toContain('Its Team subscription ends at once, with no refund')
  })

  it('says why it can’t go', () => {
    const { container, queryByRole } = render(<DeleteOrg org="acme" name="Acme" blocked="it has had a hosted plane" />)
    expect(container.textContent).toContain('It can’t be deleted: it has had a hosted plane.')
    expect(queryByRole('button')).toBeNull()
  })
})
