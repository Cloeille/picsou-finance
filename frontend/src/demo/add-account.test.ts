import { AxiosHeaders } from 'axios'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Account } from '@/types/api'

// The last step of "Add account" lists what the connection just created and lets the member
// hide some of it. In the demo that only works if a demo connector really adds its account to
// the list, and if hiding one leaves it out of the list the other screens read.

type Call = <T>(method: string, url: string, init?: { data?: unknown; params?: Record<string, unknown> }) => Promise<T>

let call: Call

beforeEach(async () => {
  // The demo keeps its accounts in module state; a fresh module keeps each test apart.
  vi.resetModules()
  const { createDemoAdapter } = await import('./index')
  const adapter = createDemoAdapter()
  call = <T,>(method: string, url: string, init: { data?: unknown; params?: Record<string, unknown> } = {}) =>
    adapter({
      method,
      url,
      headers: new AxiosHeaders(),
      params: init.params,
      data: init.data === undefined ? undefined : JSON.stringify(init.data),
    }).then((response) => response.data as T)
})

describe('demo accounts added and hidden from Add account', () => {
  it('adds the wallet a demo connection creates to the account list and serves it on its own', async () => {
    const before = await call<Account[]>('GET', '/accounts')
    const wallet = await call<Account>('POST', '/crypto/wallet', { data: { address: '0x0000000000000000000000000000000000000001' } })

    const after = await call<Account[]>('GET', '/accounts')
    expect(after.map((a) => a.id)).toEqual([...before.map((a) => a.id), wallet.id])
    expect(after.at(-1)).toMatchObject({ name: wallet.name, hidden: false })
    expect(await call<Account>('GET', `/accounts/${wallet.id}`)).toMatchObject({ id: wallet.id })
  })

  it('leaves a hidden account out of the list unless asked for it', async () => {
    const [first] = await call<Account[]>('GET', '/accounts')

    expect(await call<Account>('PUT', `/accounts/${first.id}/visibility`, { data: { hidden: true } })).toMatchObject({ id: first.id, hidden: true })

    expect((await call<Account[]>('GET', '/accounts')).some((a) => a.id === first.id)).toBe(false)
    expect((await call<Account[]>('GET', '/accounts', { params: { includeHidden: true } })).find((a) => a.id === first.id)).toMatchObject({ hidden: true })

    await call('PUT', `/accounts/${first.id}/visibility`, { data: { hidden: false } })
    expect((await call<Account[]>('GET', '/accounts')).some((a) => a.id === first.id)).toBe(true)
  })
})

describe('demo account added by hand', () => {
  it('keeps it, opens it on an empty ledger, and stores the SCPI position it is given', async () => {
    const created = await call<Account>('POST', '/accounts', { data: { name: 'Example SCPI', type: 'SCPI', currency: 'EUR', isManual: true } })

    expect((await call<Account[]>('GET', '/accounts')).some((a) => a.id === created.id)).toBe(true)
    // The ledger iterates what it gets: the adapter's {} fallback crashed the account page.
    expect(await call('GET', `/accounts/${created.id}/transactions`)).toEqual([])

    await call('PUT', `/accounts/${created.id}/scpi`, { data: { shareCount: 10, withdrawalPriceEur: 880, dividendPolicy: 'CASH' } })
    expect(await call<Account>('GET', `/accounts/${created.id}`)).toMatchObject({
      currentBalanceEur: 8800,
      scpi: { shareCount: 10, withdrawalPriceEur: 880, valuationStatus: 'OK' },
    })
  })
})

describe('demo property added by hand', () => {
  it('stores its description, keeps the located town while the address holds, and adds the fees to its cost', async () => {
    const created = await call<Account>('POST', '/accounts', { data: { name: 'Example house', type: 'REAL_ESTATE', currency: 'EUR', isManual: true } })
    const description = {
      propertyType: 'HOUSE', address: '1 rue Exemple', postalCode: '75001', city: 'Paris', surfaceArea: 95.5,
      rooms: 4, purchasePrice: 320000, notaryFees: 24800, valuationMode: 'ESTIMATED',
    }

    await call('PUT', `/accounts/${created.id}/real-estate`, { data: description })
    expect((await call<Account>('GET', `/accounts/${created.id}`)).realEstate).toMatchObject({
      propertyType: 'HOUSE', propertyKind: 'HOUSE', surfaceArea: 95.5, rooms: 4, costBasis: 344800, country: 'FR',
    })

    // A kind the server cannot read is kept as typed, with no kind of its own.
    await call('PUT', `/accounts/${created.id}/real-estate`, { data: { ...description, propertyType: 'Duplex' } })
    expect((await call<Account>('GET', `/accounts/${created.id}`)).realEstate).toMatchObject({
      propertyType: 'Duplex', propertyKind: null,
    })
  })

  it('refuses to describe an account it does not hold', async () => {
    await expect(call('PUT', '/accounts/987654321/real-estate', { data: { purchasePrice: 1 } }))
      .rejects.toMatchObject({ response: { status: 404 } })
  })
})

describe('demo account the demo does not hold', () => {
  it('answers 404, as the server does, rather than an empty account the page cannot draw', async () => {
    await expect(call('GET', '/accounts/987654321')).rejects.toMatchObject({ response: { status: 404 } })
  })
})
