import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'

const { post } = vi.hoisted(() => ({ post: vi.fn() }))
vi.mock('@/lib/api-client', () => ({
  api: { get: async () => ({ data: { isActive: false, status: null, lastSyncedAt: null } }), post },
}))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { DegiroPanel } = await import('./DegiroPanel')

it('requires a six-digit DEGIRO code and keeps leading zeroes', async () => {
  post.mockResolvedValueOnce({ data: { processId: 'p1', totpRequired: true } })
    .mockResolvedValueOnce({ data: { isActive: true } })
  render(<QueryClientProvider client={new QueryClient()}><DegiroPanel /></QueryClientProvider>)
  fireEvent.change(await screen.findByLabelText('sync.degiro.username'), { target: { value: 'sample' } })
  expect(screen.getByText('sync.degiro.scope')).toBeVisible()
  const password = screen.getByLabelText('sync.degiro.password')
  expect(password).toHaveAttribute('type', 'password')
  fireEvent.change(password, { target: { value: 'synthetic' } })
  const submit = () => screen.getByRole('button', { name: 'sync.degiro.connect' })
  fireEvent.click(submit())
  const code = await screen.findByLabelText('sync.degiro.totpCode')
  fireEvent.change(code, { target: { value: '0012' } })
  // Never greyed out: a short code is refused under the field.
  fireEvent.click(submit())
  expect(screen.getAllByText('sync.field.digitsExact').length).toBeGreaterThan(0)
  expect(post).toHaveBeenCalledTimes(1)
  fireEvent.change(code, { target: { value: '001234' } })
  fireEvent.click(submit())
  await waitFor(() => expect(post).toHaveBeenLastCalledWith('/degiro/auth/complete', { processId: 'p1', code: '001234' }))
})
