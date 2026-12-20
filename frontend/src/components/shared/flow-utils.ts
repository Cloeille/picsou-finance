import type { TFunction } from 'i18next'
import type { CashflowFlowResponse, FlowLink, FlowNode } from '@/types/api'

/**
 * Pure helpers for the cashflow flow visualisations (Sankey + FlowBars). Kept in a
 * component-free module so the chart components stay Fast-Refresh-friendly
 * (react-refresh/only-export-components) while still sharing label/colour resolution.
 *
 * Backend `FlowNode`s are either real categories (carry their own `label`/`color`) or
 * `__…__` sentinels (label/color null) that we localise and colour here, so the Sankey
 * and the mobile bars always agree on naming.
 */

const SYNTHETIC_LABEL_KEY: Record<string, string> = {
  __hub__: 'budget.flow.node.hub',
  __income_other__: 'budget.flow.node.incomeOther',
  __unspent__: 'budget.flow.node.unspent',
  __shortfall__: 'budget.flow.node.shortfall',
  __transfer_out__: 'budget.flow.node.transferOut',
  __transfer_in__: 'budget.flow.node.transferIn',
  __expense_uncat__: 'budget.flow.node.uncategorized',
  __expense_more__: 'budget.flow.node.moreExpenses',
}

/**
 * Node colours follow the money's role, not its category: green for what comes in and what is
 * kept (income, savings, money left unspent), a paler green for money that comes in without being
 * earned (taken back from savings, received from other accounts), grey for what goes out, and red
 * only for a shortfall taken from the balance. Every node is named beside it, so a hue per
 * category would add colour without adding meaning. Theme tokens, so dark mode has its own steps.
 */
const IN = 'var(--color-accent)'
// The ramp's last step: lighter than the accent in light mode, deeper in dark, and still 3:1 on a card.
const IN_UNEARNED = 'var(--chart-5)'
// A mid grey: the darker secondary-text grey outweighed the green beside it in the bar lists.
const OUT = 'var(--color-border-control)'
const SHORTFALL = 'var(--color-error)'

const ROLE_COLOR: Record<FlowNode['type'], string> = {
  INCOME: IN,
  WITHDRAWAL: IN_UNEARNED,
  TRANSFER_IN: IN_UNEARNED,
  HUB: IN,
  EXPENSE: OUT,
  SAVINGS: IN,
  UNSPENT: IN,
  SHORTFALL,
  TRANSFER_OUT: OUT,
}

/** For a node of an unknown type, sent by a newer server: neutral rather than a claim. */
export const FLOW_FALLBACK_COLOR = OUT

export interface FlowLabelContext {
  /** True when transfer inflows exceed transfer outflows, so `UNSPENT` includes transfer cash. */
  unspentFromTransfers?: boolean
}

/** Whether the flow includes any savings, withdrawal, or external transfer movement. */
export function hasTransferMovements(flow: CashflowFlowResponse): boolean {
  return flow.saved > 0 || flow.withdrawn > 0 || flow.transferredIn > 0 || flow.transferredOut > 0
}

/**
 * Whether net transfer inflows (savings withdrawals + external transfers in) exceed net transfer
 * outflows (savings contributions + external transfers out). When true, a positive `UNSPENT` sink
 * reflects cash added to the checking balance from those transfers rather than unspent income alone.
 * Compared in integer cents to ignore IEEE-754 addition noise (e.g. `0.1 + 0.2`).
 */
export function isUnspentFromTransfers(flow: CashflowFlowResponse): boolean {
  return (
    Math.round((flow.withdrawn + flow.transferredIn) * 100) >
    Math.round((flow.saved + flow.transferredOut) * 100)
  )
}

/**
 * Localised display name for a node — its own label, or the sentinel's translation. An account
 * sink (`SAVINGS`) is prefixed with its asset class ("Épargne · Livret A", "Investissement · PEA");
 * a missing `assetClass` is treated as savings. A `WITHDRAWAL` source reads "Retrait · Livret A".
 * When `context.unspentFromTransfers` is true, `UNSPENT` is labelled as a balance addition instead
 * of unspent income.
 */
export function flowNodeLabel(
  node: Pick<FlowNode, 'key' | 'label'> & Partial<Pick<FlowNode, 'type' | 'assetClass'>>,
  t: TFunction,
  context?: FlowLabelContext,
): string {
  if (node.label) {
    if (node.type === 'SAVINGS') {
      const key =
        node.assetClass === 'INVESTMENT' ? 'budget.flow.node.investmentAccount' : 'budget.flow.node.savingsAccount'
      return t(key, { name: node.label })
    }
    if (node.type === 'WITHDRAWAL') {
      return t('budget.flow.node.withdrawalAccount', { name: node.label })
    }
    return node.label
  }
  if (
    context?.unspentFromTransfers &&
    (node.type === 'UNSPENT' || (node.type == null && node.key === '__unspent__'))
  ) {
    return t('budget.flow.node.addedToBalance')
  }
  const labelKey = SYNTHETIC_LABEL_KEY[node.key]
  return labelKey ? t(labelKey) : node.key
}

/** Display colour for a node — its own colour, else a semantic synthetic colour. */
export function flowNodeColor(node: Pick<FlowNode, 'type'>): string {
  return ROLE_COLOR[node.type] ?? FLOW_FALLBACK_COLOR
}

export interface FlowBar {
  node: FlowNode
  value: number
}

/**
 * Splits the flow into its two human-readable sides by reading the hub's links: every
 * link into the hub is an inflow source, every link out of it is an outflow sink. Both
 * sides are sorted largest-first. Node magnitudes live on the links (not the nodes), so
 * this is the single place that pairs each node with its amount.
 */
export function flowSides(flow: CashflowFlowResponse): { sources: FlowBar[]; sinks: FlowBar[] } {
  const hubIndex = flow.nodes.findIndex((n) => n.type === 'HUB')
  const sources: FlowBar[] = []
  const sinks: FlowBar[] = []
  if (hubIndex < 0) return { sources, sinks }

  for (const link of flow.links) {
    if (link.target === hubIndex) {
      sources.push({ node: flow.nodes[link.source], value: link.value })
    } else if (link.source === hubIndex) {
      sinks.push({ node: flow.nodes[link.target], value: link.value })
    }
  }
  sources.sort((a, b) => b.value - a.value)
  sinks.sort((a, b) => b.value - a.value)
  return { sources, sinks }
}

/**
 * Pure client-side projection of the flow graph onto budget income and expenses only (stripping
 * `SAVINGS`, `WITHDRAWAL`, `TRANSFER_IN`, and `TRANSFER_OUT`). Preserves the backend's exact
 * `flow.links` ordering (keeping `__expense_more__` last) and re-balances the hub using the exact
 * backend `flow.net` (`__shortfall__` when negative, `__unspent__` when positive, none when zero).
 * Returns an empty graph when the period contains only transfers.
 */
export function flowWithoutTransfers(flow: CashflowFlowResponse): CashflowFlowResponse {
  const base = {
    ...flow,
    saved: 0,
    withdrawn: 0,
    transferredIn: 0,
    transferredOut: 0,
  }
  const hubIndex = flow.nodes.findIndex((n) => n.type === 'HUB')
  if (hubIndex < 0) return { ...base, nodes: [], links: [] }

  const sources: FlowBar[] = []
  const sinks: FlowBar[] = []
  for (const link of flow.links) {
    if (link.target === hubIndex) {
      const node = flow.nodes[link.source]
      if (node?.type === 'INCOME') sources.push({ node, value: link.value })
    } else if (link.source === hubIndex) {
      const node = flow.nodes[link.target]
      if (node?.type === 'EXPENSE') sinks.push({ node, value: link.value })
    }
  }

  if (sources.length === 0 && sinks.length === 0) {
    return { ...base, nodes: [], links: [] }
  }

  if (flow.net < 0) {
    sources.push({
      node: { key: '__shortfall__', label: null, color: null, type: 'SHORTFALL' },
      value: Math.abs(flow.net),
    })
  } else if (flow.net > 0) {
    sinks.push({
      node: { key: '__unspent__', label: null, color: null, type: 'UNSPENT' },
      value: flow.net,
    })
  }

  const nodes: FlowNode[] = []
  const links: FlowLink[] = []
  const newHubIndex = sources.length

  for (let i = 0; i < sources.length; i++) {
    nodes.push(sources[i].node)
    links.push({ source: i, target: newHubIndex, value: sources[i].value })
  }
  nodes.push(flow.nodes[hubIndex])
  for (const sink of sinks) {
    links.push({ source: newHubIndex, target: nodes.length, value: sink.value })
    nodes.push(sink.node)
  }

  return { ...base, nodes, links }
}

/**
 * The diagram's nodes and links, without the hub when a single source feeds it: one income
 * running into the hub drew a flat ribbon as tall as that income across half the diagram, a block
 * that said nothing the income's own node did not. The source then feeds each outflow itself and
 * the ribbons take the whole width. With two sources or more the hub stays: it is where they meet.
 *
 * Fresh copies either way: Recharts lays its data out in place.
 */
export function sankeyGraph(flow: Pick<CashflowFlowResponse, 'nodes' | 'links'>): { nodes: FlowNode[]; links: FlowLink[] } {
  const hub = flow.nodes.findIndex((n) => n.type === 'HUB')
  const into = flow.links.filter((l) => l.target === hub)
  if (hub < 0 || into.length !== 1) {
    return { nodes: flow.nodes.map((n) => ({ ...n })), links: flow.links.map((l) => ({ ...l })) }
  }
  const source = into[0].source
  const reindex = (i: number) => (i > hub ? i - 1 : i)
  return {
    nodes: flow.nodes.filter((_, i) => i !== hub).map((n) => ({ ...n })),
    links: flow.links
      .filter((l) => l.target !== hub)
      .map((l) => ({ ...l, source: reindex(l.source === hub ? source : l.source), target: reindex(l.target) })),
  }
}
