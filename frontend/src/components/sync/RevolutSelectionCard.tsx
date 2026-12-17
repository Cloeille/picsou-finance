import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { FieldStatus } from '@astryxdesign/core/FieldStatus'
import { Text } from '@astryxdesign/core/Text'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import type { DiscoveredRevolutAccount } from '@/types/api'

interface RevolutSelectionCardProps {
  discovered: DiscoveredRevolutAccount[]
  onConfirm: (selectedExternalIds: string[]) => void
  confirming?: boolean
}

interface AccountNode {
  account: DiscoveredRevolutAccount
  children: DiscoveredRevolutAccount[]
}

/**
 * Post-discovery step: lets the user pick which of the harvested wallets/pockets/vaults
 * to actually import. Seeded from `alreadyImported` (unticking a previously-imported
 * account soft-deletes it on confirm; ticking a new one imports it) — a lazy `useState`
 * initializer keyed on the `discovered` prop, no populate-on-mount effect (see
 * docs/conventions/frontend.md's key-remount rule).
 */
export function RevolutSelectionCard({ discovered, onConfirm, confirming = false }: RevolutSelectionCardProps) {
  const { t } = useTranslation()

  const [attempted, setAttempted] = useState(false)
  const [checked, setChecked] = useState<Record<string, boolean>>(() =>
    Object.fromEntries(discovered.map((d) => [d.externalId, d.alreadyImported]))
  )

  // Children whose parent isn't in this batch (e.g. a vault with no wallet returned)
  // render top-level instead of being silently dropped.
  const tree = useMemo<AccountNode[]>(() => {
    const ids = new Set(discovered.map((d) => d.externalId))
    const childrenByParent = new Map<string, DiscoveredRevolutAccount[]>()
    const roots: DiscoveredRevolutAccount[] = []
    for (const account of discovered) {
      if (account.parentExternalId && ids.has(account.parentExternalId)) {
        const siblings = childrenByParent.get(account.parentExternalId) ?? []
        siblings.push(account)
        childrenByParent.set(account.parentExternalId, siblings)
      } else {
        roots.push(account)
      }
    }
    return roots.map((account) => ({ account, children: childrenByParent.get(account.externalId) ?? [] }))
  }, [discovered])

  const allSelected = discovered.length > 0 && discovered.every((d) => checked[d.externalId])
  const someSelected = discovered.some((d) => checked[d.externalId])

  function toggleAll(value: boolean) {
    setChecked(Object.fromEntries(discovered.map((d) => [d.externalId, value])))
  }

  // Ticking a child also ticks its parent — a picked pocket must never end up orphaned,
  // since the wallet has to be persisted first for the pocket's parentAccountId to resolve.
  function toggleChild(parentExternalId: string, externalId: string, value: boolean) {
    setChecked((prev) => {
      const next = { ...prev, [externalId]: value }
      if (value) next[parentExternalId] = true
      return next
    })
  }

  // Unticking a parent also unticks its children: a pocket cannot come in without its wallet.
  function toggleParent(node: AccountNode, value: boolean) {
    setChecked((prev) => {
      const next = { ...prev, [node.account.externalId]: value }
      if (!value) {
        for (const child of node.children) next[child.externalId] = false
      }
      return next
    })
  }

  function handleConfirm() {
    // Adding is all this step does: with nothing ticked, the press says so over the button.
    if (!someSelected) {
      setAttempted(true)
      return
    }
    onConfirm(discovered.filter((d) => checked[d.externalId]).map((d) => d.externalId))
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Text weight="semibold">{t('sync.revolut.selection.title')}</Text>
        <CheckboxInput
          label={t('sync.revolut.selection.selectAll')}
          // Some but not all: the box says so, and a press selects them all.
          value={allSelected ? true : someSelected ? 'indeterminate' : false}
          onChange={(value) => toggleAll(value)}
        />
      </div>

      <ul className="flex flex-col divide-y divide-border">
        {tree.map((node) => (
          <li key={node.account.externalId} className="flex flex-col gap-1 py-2">
            <AccountRow
              account={node.account}
              checked={checked[node.account.externalId] ?? false}
              onCheckedChange={(v) => toggleParent(node, v)}
            />
            {node.children.length > 0 && (
              // Indented under their wallet, the line that joins them saying whose they are.
              <ul className="ml-2.5 flex flex-col gap-1 border-l border-border pl-4">
                {node.children.map((child) => (
                  <li key={child.externalId}>
                    <AccountRow
                      account={child}
                      checked={checked[child.externalId] ?? false}
                      onCheckedChange={(v) => toggleChild(node.account.externalId, child.externalId, v)}
                    />
                  </li>
                ))}
              </ul>
            )}
          </li>
        ))}
      </ul>

      {attempted && !someSelected && (
        <FieldStatus type="error" variant="detached" message={t('sync.revolut.selection.noneSelected')} />
      )}
      <Button
        label={confirming ? t('sync.revolut.selection.importing') : t('sync.revolut.selection.confirm')}
        variant="primary"
        width="100%"
        isLoading={confirming}
        onClick={handleConfirm}
      />
    </div>
  )
}

function AccountRow({
  account,
  checked,
  onCheckedChange,
}: {
  account: DiscoveredRevolutAccount
  checked: boolean
  onCheckedChange: (value: boolean) => void
}) {
  const { t } = useTranslation()
  // One fact under the name, the box's description being a single line: an account already
  // imported says so, which matters more than its count; joined by « · », the two read as a run.
  const details = account.alreadyImported
    ? t('sync.revolut.selection.alreadyImported')
    : t('sync.revolut.selection.transactions', { count: account.transactionCount })
  return (
    <div className="flex items-start justify-between gap-3">
      {/* The whole label ticks the box: the name and what it holds are one target. */}
      <div className="min-w-0">
        <CheckboxInput label={account.name} description={details} value={checked} onChange={onCheckedChange} />
      </div>
      <Text weight="semibold" hasTabularNumbers className="shrink-0">
        <CurrencyDisplay value={account.balance} currency={account.currency} />
      </Text>
    </div>
  )
}
