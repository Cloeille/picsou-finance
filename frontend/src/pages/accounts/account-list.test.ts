import { describe, expect, it } from 'vitest'
import type { Account, AccountType } from '@/types/api'
import { groupAccountEntries, listedAmount, moveInGroup, netWorthContribution } from './account-list'

function account(id: number, type: AccountType, balance: number): Account {
  return {
    id,
    name: `Account ${id}`,
    type,
    currentBalanceEur: balance,
  } as Account
}
const entry = (a: Account, pockets: Account[] = []) => ({ account: a, pockets })

describe('groupAccountEntries', () => {
  it('lists everyday money first and debts last, keeping the order inside a group', () => {
    const groups = groupAccountEntries([
      entry(account(1, 'LOAN', 9000)),
      entry(account(2, 'PEA', 500)),
      entry(account(3, 'LIVRET_A', 200)),
      entry(account(4, 'CHECKING', 50)),
      entry(account(5, 'LDDS', 100)),
    ])

    expect(groups.map((g) => g.group)).toEqual(['CHECKING', 'SAVINGS', 'STOCKS', 'DEBTS'])
    expect(groups[1].entries.map((e) => e.account.id)).toEqual([3, 5])
    expect(groups[1].total).toBe(300)
  })

  it('counts what a card and a loan owe as positive amounts', () => {
    const [debts] = groupAccountEntries([entry(account(1, 'LOAN', 9000)), entry(account(2, 'CREDIT_CARD', -400))])

    expect(listedAmount(account(2, 'CREDIT_CARD', -400))).toBe(400)
    expect(debts.total).toBe(9400)
  })

  it("counts only the member's share of a co-owned account", () => {
    const house = { ...account(1, 'REAL_ESTATE', 400000), sharePercent: 50 }
    const mortgage = { ...account(2, 'LOAN', 200000), sharePercent: 50 }
    const groups = groupAccountEntries([entry(house), entry(mortgage)])

    expect(groups.map((g) => g.total)).toEqual([200000, 100000])
    expect(netWorthContribution(house) + netWorthContribution(mortgage)).toBe(100000)
  })

  it("leaves a wallet's pockets out of the total, their balance being in the wallet's", () => {
    const [checking] = groupAccountEntries([entry(account(1, 'CHECKING', 1000), [account(2, 'CHECKING', 300)])])

    expect(checking.total).toBe(1000)
  })
})

describe('moveInGroup', () => {
  const groups = groupAccountEntries([
    entry(account(1, 'CHECKING', 1)),
    entry(account(2, 'CHECKING', 1)),
    entry(account(3, 'PEA', 1)),
  ])

  it('swaps an account with its neighbour and saves every group in order', () => {
    expect(moveInGroup(groups, 2, -1)).toEqual([2, 1, 3])
  })

  it('does not move an account out of its group', () => {
    expect(moveInGroup(groups, 2, 1)).toBeNull()
    expect(moveInGroup(groups, 3, -1)).toBeNull()
  })
})
