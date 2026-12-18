import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, unknown>) => (values ? `${key} ${JSON.stringify(values)}` : key),
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const api = vi.hoisted(() => ({ updateSyncSchedule: vi.fn() }))
vi.mock('@/features/admin/api', () => ({ adminApi: api }))

const { SyncScheduleSection } = await import('./SyncScheduleSection')

function renderSection(times: string[], timezone = 'Europe/Paris') {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={qc}>
      <SyncScheduleSection settings={{ times, timezone }} />
    </QueryClientProvider>,
  )
}

const save = () => screen.getByRole('button', { name: 'common.save' })
const removeButtons = () => screen.queryAllByRole('button', { name: /^admin\.syncSchedule\.removeTime/ })

describe('SyncScheduleSection', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    api.updateSyncSchedule.mockResolvedValue(undefined)
  })

  it('shows the saved time on a 24-hour clock with Save asleep and no remove button', () => {
    renderSection(['18:00'])
    expect(screen.getByDisplayValue('18:00')).toBeInTheDocument()
    expect(save()).toHaveAttribute('aria-disabled', 'true')
    expect(removeButtons()).toHaveLength(0)
  })

  it('says the times are the server city\'s, without its IANA id', () => {
    renderSection(['08:00'])
    expect(screen.getByText(/admin\.syncSchedule\.descriptionCity .*"city":"Paris"/)).toBeInTheDocument()
    expect(screen.queryByText(/Europe\/Paris/)).not.toBeInTheDocument()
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
    expect(screen.getByText('admin.syncSchedule.invalid')).toHaveAttribute('role', 'alert')
    // Save is greyed out only while nothing changed: here it is pressable and saves nothing.
    fireEvent.click(save())
    expect(api.updateSyncSchedule).not.toHaveBeenCalled()
  })

  it('removes a time down to one', () => {
    renderSection(['08:00', '18:00'])
    fireEvent.click(removeButtons()[1])
    expect(screen.queryByDisplayValue('18:00')).toBeNull()
    expect(save()).not.toHaveAttribute('aria-disabled')
    expect(removeButtons()).toHaveLength(0)
  })
})
