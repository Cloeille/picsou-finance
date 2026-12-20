import type { TFunction } from 'i18next'
import { describe, expect, it } from 'vitest'
import type { CashflowFlowResponse, FlowNode } from '@/types/api'
import {
  FLOW_FALLBACK_COLOR,
  flowNodeColor,
  flowNodeLabel,
  flowSides,
  flowWithoutTransfers,
  hasTransferMovements,
  isUnspentFromTransfers,
  sankeyGraph,
} from './flow-utils'

// A stub translator that echoes the key, so we can assert which key was looked up.
const tEcho = ((key: string) => key) as unknown as TFunction

describe('flowNodeLabel', () => {
  it('prefers a node’s own label (real category)', () => {
    expect(flowNodeLabel({ key: 'cat:2', label: 'Courses' }, tEcho)).toBe('Courses')
  })

  it('translates synthetic sentinels via their i18n key', () => {
    expect(flowNodeLabel({ key: '__hub__', label: null }, tEcho)).toBe('budget.flow.node.hub')
    expect(flowNodeLabel({ key: '__unspent__', label: null }, tEcho)).toBe('budget.flow.node.unspent')
    expect(flowNodeLabel({ key: '__shortfall__', label: null }, tEcho)).toBe('budget.flow.node.shortfall')
    expect(flowNodeLabel({ key: '__expense_uncat__', label: null }, tEcho)).toBe(
      'budget.flow.node.uncategorized',
    )
  })

  it('prefixes a savings account sink with its asset class', () => {
    const tSpy = ((key: string, opts?: { name: string }) => `${key}|${opts?.name}`) as unknown as TFunction
    expect(
      flowNodeLabel({ key: 'acct:1', label: 'Livret A', type: 'SAVINGS', assetClass: 'SAVINGS' }, tSpy),
    ).toBe('budget.flow.node.savingsAccount|Livret A')
    expect(
      flowNodeLabel({ key: 'acct:2', label: 'PEA', type: 'SAVINGS', assetClass: 'INVESTMENT' }, tSpy),
    ).toBe('budget.flow.node.investmentAccount|PEA')
    // A missing assetClass defaults to the savings wording.
    expect(flowNodeLabel({ key: 'acct:3', label: 'LEP', type: 'SAVINGS' }, tSpy)).toBe(
      'budget.flow.node.savingsAccount|LEP',
    )
  })

  it('labels a withdrawal source with its account name', () => {
    const tSpy = ((key: string, opts?: { name: string }) => `${key}|${opts?.name}`) as unknown as TFunction
    expect(
      flowNodeLabel({ key: 'acct:1', label: 'Livret A', type: 'WITHDRAWAL', assetClass: 'SAVINGS' }, tSpy),
    ).toBe('budget.flow.node.withdrawalAccount|Livret A')
  })

  it('translates the transfer in/out sentinels', () => {
    expect(flowNodeLabel({ key: '__transfer_out__', label: null }, tEcho)).toBe('budget.flow.node.transferOut')
    expect(flowNodeLabel({ key: '__transfer_in__', label: null }, tEcho)).toBe('budget.flow.node.transferIn')
  })

  it('leaves a category node label unchanged', () => {
    expect(flowNodeLabel({ key: 'cat:2', label: 'Courses', type: 'EXPENSE', assetClass: null }, tEcho)).toBe('Courses')
  })

  it('falls back to the raw key for an unknown sentinel', () => {
    expect(flowNodeLabel({ key: '__mystery__', label: null }, tEcho)).toBe('__mystery__')
  })

  it('labels UNSPENT as addedToBalance only when unspentFromTransfers is true', () => {
    expect(
      flowNodeLabel({ key: '__unspent__', label: null, type: 'UNSPENT' }, tEcho, {
        unspentFromTransfers: true,
      }),
    ).toBe('budget.flow.node.addedToBalance')
    expect(
      flowNodeLabel({ key: '__unspent__', label: null, type: 'UNSPENT' }, tEcho, {
        unspentFromTransfers: false,
      }),
    ).toBe('budget.flow.node.unspent')
    // Non-UNSPENT nodes are unaffected by the context flag.
    expect(
      flowNodeLabel({ key: '__shortfall__', label: null, type: 'SHORTFALL' }, tEcho, {
        unspentFromTransfers: true,
      }),
    ).toBe('budget.flow.node.shortfall')
  })
})

describe('flowNodeColor', () => {
  it('colours by the money’s role, never by a category’s own colour', () => {
    // A category or an account colour would paint the diagram in every hue: names say which is which.
    expect(flowNodeColor({ type: 'EXPENSE' })).toBe('var(--color-border-control)')
    expect(flowNodeColor({ type: 'INCOME' })).toBe('var(--color-accent)')
  })

  it('keeps green for what is kept and paler green for money in that was not earned', () => {
    expect(flowNodeColor({ type: 'SAVINGS' })).toBe('var(--color-accent)')
    expect(flowNodeColor({ type: 'UNSPENT' })).toBe('var(--color-accent)')
    expect(flowNodeColor({ type: 'WITHDRAWAL' })).toBe('var(--chart-5)')
    expect(flowNodeColor({ type: 'TRANSFER_IN' })).toBe('var(--chart-5)')
  })

  it('keeps red for a shortfall only: money sent elsewhere is grey like spending', () => {
    expect(flowNodeColor({ type: 'SHORTFALL' })).toBe('var(--color-error)')
    expect(flowNodeColor({ type: 'TRANSFER_OUT' })).toBe('var(--color-border-control)')
  })

  it('stays neutral for a node type this client does not know', () => {
    expect(flowNodeColor({ type: 'MYSTERY' as never })).toBe(FLOW_FALLBACK_COLOR)
  })
})

describe('flowSides', () => {
  // Salary → hub → {Logement, Livret A}: a balanced graph (income = expense + saved).
  const flow: CashflowFlowResponse = {
    period: 'CYCLE',
    from: '2025-03-01',
    to: '2025-03-31',
    income: 3000,
    expense: 1000,
    net: 2000,
    saved: 2000,
    withdrawn: 0,
    transferredOut: 0,
    transferredIn: 0,
    nodes: [
      { key: 'cat:1', label: 'Salaire', color: '#10b981', type: 'INCOME' },
      { key: '__hub__', label: null, color: null, type: 'HUB' },
      { key: 'cat:2', label: 'Logement', color: '#6366f1', type: 'EXPENSE' },
      { key: 'acct:1', label: 'Livret A', color: '#22c55e', type: 'SAVINGS' },
    ],
    links: [
      { source: 0, target: 1, value: 3000 },
      { source: 1, target: 2, value: 1000 },
      { source: 1, target: 3, value: 2000 },
    ],
  }

  it('splits links into sources (into hub) and sinks (out of hub)', () => {
    const { sources, sinks } = flowSides(flow)
    expect(sources.map((s) => s.node.key)).toEqual(['cat:1'])
    expect(sinks.map((s) => s.node.key)).toEqual(['acct:1', 'cat:2']) // sorted desc by value
    expect(sources[0].value).toBe(3000)
    expect(sinks[0].value).toBe(2000)
  })

  it('returns empty sides when there is no hub', () => {
    const { sources, sinks } = flowSides({ ...flow, nodes: [], links: [] })
    expect(sources).toEqual([])
    expect(sinks).toEqual([])
  })
})

function makeFlow(overrides: Partial<CashflowFlowResponse> = {}): CashflowFlowResponse {
  return {
    period: 'CYCLE',
    from: '2026-01-01',
    to: '2026-01-31',
    income: 0,
    expense: 0,
    net: 0,
    saved: 0,
    withdrawn: 0,
    transferredOut: 0,
    transferredIn: 0,
    nodes: [],
    links: [],
    ...overrides,
  }
}

describe('hasTransferMovements & isUnspentFromTransfers', () => {
  it('flags multi-livret net withdrawal with negative budget net', () => {
    const flow = makeFlow({
      income: 2400,
      expense: 2550.25,
      net: -150.25,
      withdrawn: 1500,
      saved: 800,
    })
    expect(hasTransferMovements(flow)).toBe(true)
    expect(isUnspentFromTransfers(flow)).toBe(true)
  })

  it('keeps normal surplus months with savings as unspent income', () => {
    const flow = makeFlow({
      income: 3000,
      expense: 1000,
      net: 2000,
      saved: 500,
      withdrawn: 0,
    })
    expect(hasTransferMovements(flow)).toBe(true)
    expect(isUnspentFromTransfers(flow)).toBe(false)
  })

  it('does not flag an exact livret-to-livret transfer (withdrawn == saved)', () => {
    const flow = makeFlow({
      income: 2000,
      expense: 1500,
      net: 500,
      withdrawn: 500,
      saved: 500,
    })
    expect(hasTransferMovements(flow)).toBe(true)
    expect(isUnspentFromTransfers(flow)).toBe(false)
  })

  it('flags positive budget net combined with a savings withdrawal', () => {
    const flow = makeFlow({
      income: 2000,
      expense: 1500,
      net: 500,
      withdrawn: 300,
      saved: 0,
    })
    expect(hasTransferMovements(flow)).toBe(true)
    expect(isUnspentFromTransfers(flow)).toBe(true)
  })

  it('ignores IEEE-754 floating-point noise (0.1 + 0.2 vs 0.3) while catching 1-cent differences', () => {
    const equal = makeFlow({
      withdrawn: 0.1,
      transferredIn: 0.2,
      saved: 0.3,
      transferredOut: 0,
    })
    expect(isUnspentFromTransfers(equal)).toBe(false)

    const oneCentMore = makeFlow({
      withdrawn: 0.1,
      transferredIn: 0.21,
      saved: 0.3,
      transferredOut: 0,
    })
    expect(isUnspentFromTransfers(oneCentMore)).toBe(true)
  })

  it('flags an external transfer in that covers a budget deficit', () => {
    const flow = makeFlow({
      income: 1000,
      expense: 1200,
      net: -200,
      transferredIn: 500,
    })
    expect(hasTransferMovements(flow)).toBe(true)
    expect(isUnspentFromTransfers(flow)).toBe(true)
  })

  it('returns false for both predicates when the period has no transfers at all', () => {
    const flow = makeFlow({ income: 2000, expense: 1500, net: 500 })
    expect(hasTransferMovements(flow)).toBe(false)
    expect(isUnspentFromTransfers(flow)).toBe(false)
  })
})

describe('flowWithoutTransfers', () => {
  it('projects a multi-livret deficit onto income + shortfall -> expenses', () => {
    const full = makeFlow({
      income: 2400,
      expense: 2550.25,
      net: -150.25,
      withdrawn: 1500,
      saved: 800,
      nodes: [
        { key: 'cat:1', label: 'Salaire', color: '#10b981', type: 'INCOME' },
        { key: 'acct:10', label: 'LDDS', color: '#f59e0b', type: 'WITHDRAWAL', assetClass: 'SAVINGS' },
        { key: '__hub__', label: null, color: null, type: 'HUB' },
        { key: 'cat:2', label: 'Logement', color: '#6366f1', type: 'EXPENSE' },
        { key: 'acct:11', label: 'LEP', color: '#22c55e', type: 'SAVINGS', assetClass: 'SAVINGS' },
        { key: '__unspent__', label: null, color: null, type: 'UNSPENT' },
      ],
      links: [
        { source: 0, target: 2, value: 2400 },
        { source: 1, target: 2, value: 1500 },
        { source: 2, target: 3, value: 2550.25 },
        { source: 2, target: 4, value: 800 },
        { source: 2, target: 5, value: 549.75 },
      ],
    })

    const projected = flowWithoutTransfers(full)
    expect(projected.saved).toBe(0)
    expect(projected.withdrawn).toBe(0)
    expect(projected.transferredIn).toBe(0)
    expect(projected.transferredOut).toBe(0)
    expect(isUnspentFromTransfers(projected)).toBe(false)
    expect(projected.nodes.map((n) => n.key)).toEqual(['cat:1', '__shortfall__', '__hub__', 'cat:2'])
    expect(projected.links).toEqual([
      { source: 0, target: 2, value: 2400 },
      { source: 1, target: 2, value: 150.25 },
      { source: 2, target: 3, value: 2550.25 },
    ])
  })

  it('re-balances a positive-net period with __unspent__ equal to backend net', () => {
    const full = makeFlow({
      income: 2000,
      expense: 1500,
      net: 500,
      withdrawn: 300,
      nodes: [
        { key: 'cat:1', label: 'Salaire', color: '#10b981', type: 'INCOME' },
        { key: 'acct:10', label: 'Livret A', color: '#f59e0b', type: 'WITHDRAWAL', assetClass: 'SAVINGS' },
        { key: '__hub__', label: null, color: null, type: 'HUB' },
        { key: 'cat:2', label: 'Courses', color: '#6366f1', type: 'EXPENSE' },
        { key: '__unspent__', label: null, color: null, type: 'UNSPENT' },
      ],
      links: [
        { source: 0, target: 2, value: 2000 },
        { source: 1, target: 2, value: 300 },
        { source: 2, target: 3, value: 1500 },
        { source: 2, target: 4, value: 800 },
      ],
    })

    const projected = flowWithoutTransfers(full)
    expect(isUnspentFromTransfers(projected)).toBe(false)
    expect(projected.nodes.map((n) => n.key)).toEqual(['cat:1', '__hub__', 'cat:2', '__unspent__'])
    expect(projected.links).toEqual([
      { source: 0, target: 1, value: 2000 },
      { source: 1, target: 2, value: 1500 },
      { source: 1, target: 3, value: 500 },
    ])
  })

  it('strips external transfers in and surfaces the underlying budget shortfall', () => {
    const full = makeFlow({
      income: 1000,
      expense: 1200,
      net: -200,
      transferredIn: 500,
      nodes: [
        { key: 'cat:1', label: 'Salaire', color: '#10b981', type: 'INCOME' },
        { key: '__transfer_in__', label: null, color: null, type: 'TRANSFER_IN' },
        { key: '__hub__', label: null, color: null, type: 'HUB' },
        { key: 'cat:2', label: 'Logement', color: '#6366f1', type: 'EXPENSE' },
        { key: '__unspent__', label: null, color: null, type: 'UNSPENT' },
      ],
      links: [
        { source: 0, target: 2, value: 1000 },
        { source: 1, target: 2, value: 500 },
        { source: 2, target: 3, value: 1200 },
        { source: 2, target: 4, value: 300 },
      ],
    })

    const projected = flowWithoutTransfers(full)
    expect(projected.nodes.map((n) => n.key)).toEqual(['cat:1', '__shortfall__', '__hub__', 'cat:2'])
    expect(projected.links).toEqual([
      { source: 0, target: 2, value: 1000 },
      { source: 1, target: 2, value: 200 },
      { source: 2, target: 3, value: 1200 },
    ])
  })

  it('returns an empty graph for a transfers-only period', () => {
    const transfersOnly = makeFlow({
      income: 0,
      expense: 0,
      net: 0,
      withdrawn: 1000,
      saved: 1000,
      nodes: [
        { key: 'acct:1', label: 'LDDS', color: '#f59e0b', type: 'WITHDRAWAL', assetClass: 'SAVINGS' },
        { key: '__hub__', label: null, color: null, type: 'HUB' },
        { key: 'acct:2', label: 'LEP', color: '#22c55e', type: 'SAVINGS', assetClass: 'SAVINGS' },
      ],
      links: [
        { source: 0, target: 1, value: 1000 },
        { source: 1, target: 2, value: 1000 },
      ],
    })

    const projected = flowWithoutTransfers(transfersOnly)
    expect(projected.nodes).toEqual([])
    expect(projected.links).toEqual([])
    expect(projected.saved).toBe(0)
    expect(projected.withdrawn).toBe(0)
  })

  it('adds no balancing node when budget income equals budget expense (net === 0)', () => {
    const balanced = makeFlow({
      income: 1000,
      expense: 1000,
      net: 0,
      nodes: [
        { key: 'cat:1', label: 'Salaire', color: '#10b981', type: 'INCOME' },
        { key: '__hub__', label: null, color: null, type: 'HUB' },
        { key: 'cat:2', label: 'Logement', color: '#6366f1', type: 'EXPENSE' },
      ],
      links: [
        { source: 0, target: 1, value: 1000 },
        { source: 1, target: 2, value: 1000 },
      ],
    })

    const projected = flowWithoutTransfers(balanced)
    expect(projected.nodes.map((n) => n.key)).toEqual(['cat:1', '__hub__', 'cat:2'])
    expect(projected.links).toEqual([
      { source: 0, target: 1, value: 1000 },
      { source: 1, target: 2, value: 1000 },
    ])
  })

  it('preserves backend link ordering so __expense_more__ stays last among expenses', () => {
    const withMore = makeFlow({
      income: 2000,
      expense: 2000,
      net: 0,
      saved: 200,
      withdrawn: 200,
      nodes: [
        { key: 'cat:1', label: 'Salaire', color: '#10b981', type: 'INCOME' },
        { key: 'acct:1', label: 'Livret A', color: '#f59e0b', type: 'WITHDRAWAL', assetClass: 'SAVINGS' },
        { key: '__hub__', label: null, color: null, type: 'HUB' },
        { key: 'cat:2', label: 'Logement', color: '#6366f1', type: 'EXPENSE' },
        { key: 'cat:3', label: 'Courses', color: '#ef4444', type: 'EXPENSE' },
        { key: '__expense_more__', label: null, color: null, type: 'EXPENSE' },
        { key: 'acct:2', label: 'PEA', color: '#22c55e', type: 'SAVINGS', assetClass: 'INVESTMENT' },
      ],
      links: [
        { source: 0, target: 2, value: 2000 },
        { source: 1, target: 2, value: 200 },
        { source: 2, target: 3, value: 1000 },
        { source: 2, target: 4, value: 300 },
        { source: 2, target: 5, value: 700 },
        { source: 2, target: 6, value: 200 },
      ],
    })

    const projected = flowWithoutTransfers(withMore)
    expect(projected.nodes.map((n) => n.key)).toEqual([
      'cat:1',
      '__hub__',
      'cat:2',
      'cat:3',
      '__expense_more__',
    ])
    expect(projected.links.map((l) => l.value)).toEqual([2000, 1000, 300, 700])
  })
})

describe('sankeyGraph', () => {
  const node = (key: string, type: FlowNode['type']): FlowNode => ({ key, label: key, color: null, type })

  // The bug: a lone income ran into the hub as a flat ribbon as tall as itself, a block across
  // half the diagram.
  it('lets a single income feed each outflow itself, without the hub', () => {
    const graph = sankeyGraph({
      nodes: [node('salary', 'INCOME'), node('__hub__', 'HUB'), node('rent', 'EXPENSE'), node('pea', 'SAVINGS')],
      links: [
        { source: 0, target: 1, value: 1300 },
        { source: 1, target: 2, value: 900 },
        { source: 1, target: 3, value: 400 },
      ],
    })

    expect(graph.nodes.map((n) => n.key)).toEqual(['salary', 'rent', 'pea'])
    expect(graph.links).toEqual([
      { source: 0, target: 1, value: 900 },
      { source: 0, target: 2, value: 400 },
    ])
  })

  it('keeps the hub where two incomes meet', () => {
    const flow = {
      nodes: [node('salary', 'INCOME'), node('rent-in', 'INCOME'), node('__hub__', 'HUB'), node('food', 'EXPENSE')],
      links: [
        { source: 0, target: 2, value: 1000 },
        { source: 1, target: 2, value: 200 },
        { source: 2, target: 3, value: 1200 },
      ],
    }
    const graph = sankeyGraph(flow)

    expect(graph).toEqual(flow)
    // Copies, since Recharts lays its data out in place.
    expect(graph.nodes[0]).not.toBe(flow.nodes[0])
  })
})
