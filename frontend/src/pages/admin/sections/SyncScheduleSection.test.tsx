import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const api = vi.hoisted(() => ({ updateSyncSchedule: vi.fn() }))
vi.mock('@/features/admin/api', () => ({ adminApi: api }))

const { SyncScheduleSection } = await import('./SyncScheduleSection')

function renderSection(times: string[]) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={qc}>
      <SyncScheduleSection settings={{ times, timezone: 'Europe/Paris' }} />
    </QueryClientProvider>,
  )
}

const save = () => screen.getByRole('button', { name: 'common.save' })

describe('SyncScheduleSection', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    api.updateSyncSchedule.mockResolvedValue(undefined)
  })

  it('shows the saved time with Save disabled and no remove button', () => {
    renderSection(['08:00'])
    expect(screen.getByDisplayValue('08:00')).toBeInTheDocument()
    expect(save()).toBeDisabled()
    expect(screen.queryByRole('button', { name: 'admin.syncSchedule.removeTime' })).toBeNull()
  })

  it('adds up to four distinct times and saves them', async () => {
    renderSection(['08:00'])
    const add = screen.getByRole('button', { name: 'admin.syncSchedule.addTime' })
    fireEvent.click(add)
    fireEvent.click(add)
    fireEvent.click(add)
    expect(screen.queryByRole('button', { name: 'admin.syncSchedule.addTime' })).toBeNull()

    fireEvent.click(save())
    await waitFor(() =>
      expect(api.updateSyncSchedule).toHaveBeenCalledWith(['08:00', '12:00', '18:00', '22:00']),
    )
  })

  it('blocks a duplicate time', () => {
    renderSection(['08:00', '18:00'])
    fireEvent.change(screen.getByDisplayValue('18:00'), { target: { value: '08:00' } })
    expect(screen.getByRole('alert')).toHaveTextContent('admin.syncSchedule.invalid')
    expect(save()).toBeDisabled()
  })

  it('removes a time down to one', () => {
    renderSection(['08:00', '18:00'])
    fireEvent.click(screen.getAllByRole('button', { name: 'admin.syncSchedule.removeTime' })[1])
    expect(screen.queryByDisplayValue('18:00')).toBeNull()
    expect(save()).toBeEnabled()
  })
})
