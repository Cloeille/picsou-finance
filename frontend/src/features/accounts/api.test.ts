import { beforeEach, describe, expect, it, vi } from 'vitest'

const { get } = vi.hoisted(() => ({ get: vi.fn() }))
vi.mock('@/lib/api-client', () => ({ api: { get } }))

const { accountsApi } = await import('./api')

describe('price chart requests (#1034)', () => {
  beforeEach(() => {
    get.mockReset()
    get.mockResolvedValue({ data: [] })
  })

  it('names the line drawn, so the backend reads that line\'s price alias', async () => {
    await accountsApi.priceHistory('FR0014010OO5', 12, { accountId: 7, ticker: 'AIPRIME' })
    expect(get).toHaveBeenCalledWith('/prices/FR0014010OO5/history', {
      params: { months: 12, accountId: 7, line: 'AIPRIME' },
    })

    await accountsApi.priceIntraday('FR0014010OO5', { accountId: 7, ticker: 'AIPRIME' })
    expect(get).toHaveBeenLastCalledWith('/prices/FR0014010OO5/intraday', {
      params: { accountId: 7, line: 'AIPRIME' },
    })
  })

  it('sends no line without one, and only the account for a line without a ticker', async () => {
    await accountsApi.priceHistory('AAPL', 3)
    expect(get).toHaveBeenLastCalledWith('/prices/AAPL/history', { params: { months: 3 } })
    await accountsApi.priceIntraday('AAPL')
    expect(get).toHaveBeenLastCalledWith('/prices/AAPL/intraday', { params: undefined })
    await accountsApi.priceHistory('LU0000000001', 12, { accountId: 7, ticker: null })
    expect(get).toHaveBeenLastCalledWith('/prices/LU0000000001/history', {
      params: { months: 12, accountId: 7 },
    })
  })
})
