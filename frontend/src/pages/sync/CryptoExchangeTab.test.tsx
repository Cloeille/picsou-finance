import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'

const { apiGet, apiPost, apiDelete } = vi.hoisted(() => ({
  apiGet: vi.fn(),
  apiPost: vi.fn(),
  apiDelete: vi.fn(),
}))

vi.mock('@/lib/api-client', () => ({
  api: {
    get: apiGet,
    post: apiPost,
    delete: apiDelete,
  },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
  }),
}))

// ConfirmDialog is Radix-based; jsdom lacks these.
vi.stubGlobal(
  'ResizeObserver',
  class {
    observe() {}
    unobserve() {}
    disconnect() {}
  },
)
Object.defineProperty(document, 'elementFromPoint', {
  configurable: true,
  value: vi.fn(() => document.body),
})

const { CryptoExchangeTab } = await import('./CryptoExchangeTab')

function renderTab() {
  function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider
        client={
          new QueryClient({
            defaultOptions: {
              queries: { retry: false },
              mutations: { retry: false },
            },
          })
        }
      >
        {children}
      </QueryClientProvider>
    )
  }

  render(<CryptoExchangeTab />, { wrapper: Wrapper })
}

/** The exchange list: its trigger is named by the field's label and the exchange it shows. */
const exchangeTrigger = () => screen.getByRole('combobox', { name: /^sync\.exchanges\.type/ })
const regionTrigger = () => screen.getByRole('combobox', { name: /^sync\.exchanges\.region/ })

async function chooseExchange(name: string) {
  await chooseSelectorOption(exchangeTrigger, name)
}

async function openAddForm() {
  renderTab()
  // With no exchange connected, the empty state offers the same action as the toolbar button.
  fireEvent.click((await screen.findAllByText('sync.exchanges.add'))[0])
}

beforeEach(() => {
  apiGet.mockReset()
  apiPost.mockReset()
  apiDelete.mockReset()
  apiGet.mockResolvedValue({ data: [] })
  apiPost.mockResolvedValue({ data: {} })
})

/**
 * The exchange picker drives which credentials the form asks for. Meria authenticates with a
 * single read-only API key, and the backend rejects a stray secret with a 400 — so the form
 * hiding the field is not cosmetic, it is what keeps that error unreachable.
 */
describe('CryptoExchangeTab credential fields', () => {
  it('offers every supported exchange', async () => {
    await openAddForm()

    // Shown by the names they go by, not the API's codes.
    expect(exchangeTrigger()).toHaveTextContent('Binance')
    const list = await openSelector(exchangeTrigger)
    expect(within(list).getAllByRole('option').map(option => option.textContent)).toEqual([
      'Binance', 'Bitvavo', 'Kraken', 'Meria', 'OKX',
    ])
  })

  it('describes read-only access and submits only the API key and secret for Bitvavo', async () => {
    await openAddForm()
    expect(screen.queryByText('sync.exchanges.bitvavoKeyHelp')).not.toBeInTheDocument()
    await chooseExchange('Bitvavo')
    const key = screen.getByLabelText('sync.exchanges.apiKey')
    const secret = screen.getByLabelText('sync.exchanges.apiSecret')
    expect(key).toBeRequired()
    expect(key).toHaveAccessibleDescription('sync.exchanges.bitvavoKeyHelp')
    expect(secret).toBeRequired()
    expect(secret).toHaveAttribute('type', 'password')
    expect(screen.queryByLabelText('sync.exchanges.apiPassphrase')).not.toBeInTheDocument()
    expect(screen.queryByRole('combobox', { name: 'sync.exchanges.region' })).not.toBeInTheDocument()

    fireEvent.change(key, { target: { value: 'test-key' } })
    fireEvent.change(secret, { target: { value: 'test-secret' } })
    fireEvent.click(screen.getByText('sync.exchanges.connect'))
    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/crypto/exchange', {
      type: 'BITVAVO', apiKey: 'test-key', apiSecret: 'test-secret',
    }))
  })

  it('asks for a secret for Binance and hides it for Meria', async () => {
    await openAddForm()

    expect(screen.getByLabelText('sync.exchanges.apiSecret')).toBeRequired()
    expect(screen.queryByText('sync.exchanges.apiKeyOnly')).not.toBeInTheDocument()

    await chooseExchange('Meria')

    expect(screen.queryByLabelText('sync.exchanges.apiSecret')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('sync.exchanges.apiPassphrase')).not.toBeInTheDocument()
    // Explain the absence rather than letting the field vanish silently.
    expect(screen.getByText('sync.exchanges.apiKeyOnly')).toBeInTheDocument()
  })

  it('submits a Meria connection with the API key alone', async () => {
    await openAddForm()

    await chooseExchange('Meria')
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiKey'), {
      target: { value: 'meria-key' },
    })
    fireEvent.click(screen.getByText('sync.exchanges.connect'))

    await waitFor(() => expect(apiPost).toHaveBeenCalled())
    const [url, body] = apiPost.mock.calls[0]
    expect(url).toBe('/crypto/exchange')
    expect(body.type).toBe('MERIA')
    expect(body.apiKey).toBe('meria-key')
    expect(body.apiSecret).toBeUndefined()
    expect(body).not.toHaveProperty('apiPassphrase')
    expect(body).not.toHaveProperty('region')
  })

  it('clears the key and secret when switching exchanges', async () => {
    // Otherwise the leftover value would be posted and rejected with a 400 the user never
    // caused on purpose.
    await openAddForm()

    fireEvent.change(screen.getByLabelText('sync.exchanges.apiKey'), { target: { value: 'k' } })
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiSecret'), {
      target: { value: 'left-over-secret' },
    })

    await chooseExchange('Meria')

    // Cleared, not merely hidden: coming back shows an empty field.
    await chooseExchange('Binance')
    expect(screen.getByLabelText('sync.exchanges.apiSecret')).toHaveValue('')

    await chooseExchange('Meria')
    const key = screen.getByLabelText('sync.exchanges.apiKey')
    expect(key).toHaveValue('')
    fireEvent.change(key, { target: { value: 'meria-key' } })
    fireEvent.click(screen.getByText('sync.exchanges.connect'))

    await waitFor(() => expect(apiPost).toHaveBeenCalled())
    expect(apiPost.mock.calls[0][1].apiSecret).toBeUndefined()
  })

  it('still sends both credentials for a two-credential exchange', async () => {
    await openAddForm()

    fireEvent.change(screen.getByLabelText('sync.exchanges.apiKey'), { target: { value: 'k' } })
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiSecret'), { target: { value: 's' } })
    fireEvent.click(screen.getByText('sync.exchanges.connect'))

    await waitFor(() => expect(apiPost).toHaveBeenCalled())
    expect(apiPost.mock.calls[0][1]).toMatchObject({ type: 'BINANCE', apiKey: 'k', apiSecret: 's' })
  })

  it('describes the OKX region picker and requires and submits all four connection fields', async () => {
    await openAddForm()
    expect(screen.queryByLabelText('sync.exchanges.apiPassphrase')).not.toBeInTheDocument()
    expect(screen.queryByRole('combobox', { name: /^sync\.exchanges\.region/ })).not.toBeInTheDocument()
    await chooseExchange('OKX')
    const key = screen.getByLabelText('sync.exchanges.apiKey')
    const secret = screen.getByLabelText('sync.exchanges.apiSecret')
    expect(key).toBeRequired()
    expect(secret).toBeRequired()
    fireEvent.change(key, { target: { value: 'test-key' } })
    fireEvent.change(secret, { target: { value: 'test-secret' } })

    const passphrase = screen.getByLabelText('sync.exchanges.apiPassphrase')
    expect(passphrase).toHaveAttribute('type', 'password')
    expect(passphrase).toBeRequired()
    expect(passphrase).toHaveAttribute('maxlength', '200')
    fireEvent.change(passphrase, { target: { value: 'test-passphrase' } })

    const connect = screen.getByRole('button', { name: 'sync.exchanges.connect' })
    expect(regionTrigger()).toHaveTextContent('sync.exchanges.regionPlaceholder')
    expect(regionTrigger()).toHaveAccessibleDescription(/sync\.exchanges\.okxRegionHelp/)
    // The list is no native field: a press of Connect says a region is missing under it, and
    // Enter in a field submits nothing either.
    expect(connect).not.toHaveAttribute('aria-disabled')
    fireEvent.click(connect)
    expect(screen.getAllByText('sync.field.chooseOne').length).toBeGreaterThan(0)
    fireEvent.submit(connect.closest('form')!)
    expect(apiPost).not.toHaveBeenCalled()

    const list = await openSelector(regionTrigger)
    expect(within(list).getAllByRole('option').map(option => option.textContent)).toEqual([
      'sync.exchanges.regions.GLOBAL', 'sync.exchanges.regions.EEA', 'sync.exchanges.regions.US',
    ])
    // The list is open already: a second click on its trigger would close it.
    await act(async () => {
      fireEvent.click(within(list).getByRole('option', { name: 'sync.exchanges.regions.EEA' }))
    })
    expect(connect).not.toHaveAttribute('aria-disabled', 'true')
    fireEvent.click(connect)

    await waitFor(() => expect(apiPost).toHaveBeenCalledWith('/crypto/exchange', {
      type: 'OKX', apiKey: 'test-key', apiSecret: 'test-secret', apiPassphrase: 'test-passphrase', region: 'EEA',
    }))
  })

  it.each([
    ['OKX_REGION_MISMATCH', 'sync.exchanges.okxRegionMismatch'],
    ['OKX_NEGATIVE_BALANCE', 'sync.exchanges.okxNegativeBalance'],
    ['OKX_STAKING_RECEIPT_IN_EARN', 'sync.exchanges.okxStakingReceiptInEarn'],
    [undefined, 'The OKX API key does not exist in the selected region (50119).'],
  ])('displays the OKX connection error for code %s', async (code, expected) => {
    apiPost.mockRejectedValueOnce({
      response: {
        status: 422,
        data: { code, detail: 'The OKX API key does not exist in the selected region (50119).' },
      },
    })
    await openAddForm()
    await chooseExchange('OKX')
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiKey'), { target: { value: 'test-key' } })
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiSecret'), { target: { value: 'test-secret' } })
    fireEvent.change(screen.getByLabelText('sync.exchanges.apiPassphrase'), { target: { value: 'test-passphrase' } })
    await chooseSelectorOption(regionTrigger, 'sync.exchanges.regions.EEA')
    fireEvent.click(screen.getByRole('button', { name: 'sync.exchanges.connect' }))

    expect(await screen.findByRole('alert')).toHaveTextContent(expected)
  })

  it('shows the stored region on the connection row, the exchange named once', async () => {
    apiGet.mockResolvedValue({ data: [{ id: 1, exchangeType: 'OKX', status: 'CONNECTED', region: 'EEA' }] })
    renderTab()

    expect(await screen.findByText(/sync\.exchanges\.regions\.EEA/)).toBeInTheDocument()
    expect(screen.getAllByText('OKX')).toHaveLength(1)
    // Connected is the normal state: no word for it on the row.
    expect(screen.queryByText(/sync\.connectionStatus\.CONNECTED/)).not.toBeInTheDocument()
  })

  it('says a connection that is not working, by its name rather than its code', async () => {
    apiGet.mockResolvedValue({ data: [{ id: 1, exchangeType: 'KRAKEN', status: 'ERROR', region: null }] })
    renderTab()

    const row = (await screen.findByText('Kraken')).closest('li')!
    expect(row).toHaveTextContent('sync.connectionStatus.ERROR')
    expect(screen.queryByText('KRAKEN')).not.toBeInTheDocument()
  })

  it('puts the focus on the exchange list when the form opens, and back on Add once it closes', async () => {
    await openAddForm()
    await waitFor(() => expect(exchangeTrigger()).toHaveFocus())

    fireEvent.click(screen.getByText('common.cancel'))
    await waitFor(() => expect(screen.getByRole('button', { name: 'sync.exchanges.add' })).toHaveFocus())
  })

})
