import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { DownloadSimple } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Dialog } from '@astryxdesign/core/Dialog'
import { EmptyState } from '@astryxdesign/core/EmptyState'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { DialogActions, DialogForm, DialogLayout } from '@/components/shared/DialogForm'
import { ASSET_GROUP_OF, ASSET_GROUP_ORDER, assetGroupLabelKey } from '@/features/accounts/asset-groups'
import { useExportAccountsXlsx } from '@/features/export/hooks'
import { sheetLabels } from '@/features/export/labels'
import { accountTypeLabelKey } from '@/lib/constants'
import { formatApiError } from '@/lib/errors'
import type { Account } from '@/types/api'

interface ExportAccountsModalProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  accounts: Account[]
}

export function ExportAccountsModal({ open, onOpenChange, accounts }: ExportAccountsModalProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={560} padding={6} purpose="form">
      {/* Mounted only while open, so the selection starts fresh each time from a lazy
          initializer rather than from a reset-on-open effect. */}
      {open && <ExportPicker accounts={accounts} onClose={() => onOpenChange(false)} />}
    </Dialog>
  )
}

function ExportPicker({ accounts, onClose }: { accounts: Account[]; onClose: () => void }) {
  const { t } = useTranslation()
  const exportAccounts = useExportAccountsXlsx()
  const [error, setError] = useState<string | null>(null)
  // Export stays pressable with nothing ticked: pressing it says why under the list's box.
  const [attempted, setAttempted] = useState(false)

  // Everything selected on open: exporting the lot is the common intent, and unticking the two
  // accounts you do not want beats ticking the eight you do.
  const [selected, setSelected] = useState<Set<number>>(() => new Set(accounts.map((a) => a.id)))

  // Filed as on the Accounts page, each group in its order and by name within it, so an account
  // is found where the member already looks for it.
  const groups = useMemo(
    () =>
      ASSET_GROUP_ORDER.map((group) => ({
        group,
        accounts: accounts
          .filter((account) => ASSET_GROUP_OF[account.type] === group)
          .sort((a, b) => a.name.localeCompare(b.name)),
      })).filter((entry) => entry.accounts.length > 0),
    [accounts],
  )

  if (accounts.length === 0) {
    return (
      <DialogLayout
        title={t('accounts.export.title')}
        onClose={onClose}
        footer={
          <DialogActions>
            <Button label={t('common.close')} variant="secondary" onClick={onClose} className="picsou-touch-hit" />
          </DialogActions>
        }
      >
        <EmptyState title={t('accounts.export.empty')} icon={<Icon icon={DownloadSimple} />} isCompact />
      </DialogLayout>
    )
  }

  const allState = selected.size === accounts.length ? true : selected.size === 0 ? false : 'indeterminate'

  function toggle(id: number) {
    setSelected((prev) => {
      const next = new Set(prev)
      if (!next.delete(id)) next.add(id)
      return next
    })
  }

  function submit() {
    if (selected.size === 0) {
      setAttempted(true)
      return
    }
    setError(null)
    exportAccounts.mutate(
      { accountIds: [...selected], labels: sheetLabels(t) },
      {
        onSuccess: ({ filename }) => {
          toast.success(t('accounts.export.success', { filename }))
          onClose()
        },
        // Said in the window, which keeps the selection for a retry.
        onError: (err) => setError(formatApiError(err, t)),
      },
    )
  }

  return (
    <DialogForm
      title={t('accounts.export.title')}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('accounts.export.submit')}
      submitting={exportAccounts.isPending}
      error={error}
    >
      <Text type="supporting" color="secondary">{t('accounts.export.description')}</Text>
      <CheckboxInput
        label={t('accounts.export.all')}
        description={t('accounts.export.selected', { count: selected.size })}
        value={allState}
        // A partial selection completes first, as a header checkbox does in any list.
        onChange={() => setSelected(allState === true ? new Set() : new Set(accounts.map((a) => a.id)))}
        // Gone as soon as one account is ticked again.
        status={attempted && selected.size === 0 ? { type: 'error', message: t('accounts.export.noneSelected') } : undefined}
      />
      {groups.map(({ group, accounts: groupAccounts }) => (
        // Plain rows rather than a CheckboxList: its rows tint once ticked, and every row starts
        // ticked here, which turned the whole list into one green block.
        <section key={group} aria-labelledby={`export-group-${group}`} className="flex flex-col gap-1">
          <Text type="label" id={`export-group-${group}`} color="secondary">{t(assetGroupLabelKey(group))}</Text>
          <ul className="divide-y divide-border">
            {groupAccounts.map((account) => (
              <li key={account.id} className="flex items-center justify-between gap-3 py-2">
                <CheckboxInput
                  label={account.name}
                  description={t(accountTypeLabelKey(account.type))}
                  value={selected.has(account.id)}
                  onChange={() => toggle(account.id)}
                  className="min-w-0"
                />
                {/* A balance, not a variation: never coloured, a debt included. */}
                <CurrencyDisplay value={account.currentBalanceEur} className="shrink-0 text-sm tabular-nums" />
              </li>
            ))}
          </ul>
        </section>
      ))}
    </DialogForm>
  )
}
