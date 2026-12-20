import { afterEach, describe, expect, it } from 'vitest'
import { AxiosHeaders } from 'axios'
import { createDemoAdapter } from './index'

type Point = { priceEur: number; followed?: string }

function call(adapter: ReturnType<typeof createDemoAdapter>, method: 'GET' | 'PUT', url: string, body?: unknown) {
  return adapter({
    method, url, headers: new AxiosHeaders(), data: body === undefined ? undefined : JSON.stringify(body),
  })
}

describe('price alias demo integration (#1034)', () => {
  const adapter = createDemoAdapter()
  afterEach(async () => {
    // The demo keeps aliases in memory for the page's life: leave none behind.
    await call(adapter, 'PUT', '/accounts/1/holdings/LOYALTY/price-alias', { target: null })
  })

  it('draws the followed instrument for a line without a price of its own, marked', async () => {
    const before = await call(adapter, 'GET', '/prices/LOYALTY/history', undefined)
    expect(before.data).toEqual([])

    await call(adapter, 'PUT', '/accounts/1/holdings/loyalty/price-alias', { target: 'btc' })
    const history = (await call(adapter, 'GET', '/prices/LOYALTY/history')).data as Point[]
    const btc = (await call(adapter, 'GET', '/prices/BTC/history')).data as Point[]
    expect(history.length).toBeGreaterThan(2)
    expect(history.map(p => p.priceEur)).toEqual(btc.map(p => p.priceEur))
    expect(history.every(p => p.followed === 'BTC')).toBe(true)
    expect(btc.every(p => p.followed === undefined)).toBe(true)

    const day = (await call(adapter, 'GET', '/prices/LOYALTY/intraday')).data as Point[]
    expect(day).toHaveLength(24)
    expect(day.every(p => p.followed === 'BTC')).toBe(true)
  })
})
