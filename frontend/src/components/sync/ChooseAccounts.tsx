import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Switch } from '@astryxdesign/core/Switch'
import { Text } from '@astryxdesign/core/Text'
import { useAllAccounts, useToggleAccountVisibility } from '@/features/accounts/hooks'
import { useMoney } from '@/hooks/use-money'
import { accountTypeLabelKey } from '@/lib/constants'
import { extractErrorMessage } from '@/lib/errors'

interface ChooseAccountsProps {
  /** The accounts a connection brought, by id; null while they are still being looked for. */
  ids: ReadonlySet<number> | null
  onDone: () => void
}

/**
 * The last step of adding a bank: the accounts it brought, each with a switch to show it or not.
 * Every account comes in shown, as before; this is where a member turns off the ones they do not
 * want on screen. The switch is the one the "Shown accounts" page holds, so a hidden account
 * still syncs and can be shown again there.
 *
 * It reads the accounts from the live list rather than from what the connection returned. A switch
 * moves the moment it is pressed: waiting for the save and the refetch behind it leaves it in
 * place for a second, which reads as a press that did not take. It moves back if the save fails.
 */
export function ChooseAccounts({ ids, onDone }: ChooseAccountsProps) {
  const { t } = useTranslation()
  const money = useMoney()
  const { data: all } = useAllAccounts()
  const toggle = useToggleAccountVisibility()
  // What the member asked for, by account id, until the list catches up; a stale entry agrees
  // with the server once the save lands, so it never needs clearing on success.
  const [shown, setShown] = useState<ReadonlyMap<number, boolean>>(new Map())
  const accounts = ids && all ? all.filter((account) => ids.has(account.id)) : null

  const setVisible = (id: number, visible: boolean) => {
    setShown((current) => new Map(current).set(id, visible))
    toggle.mutate(
      { id, hidden: !visible },
      {
        onError: (err) => {
          setShown((current) => {
            const next = new Map(current)
            next.delete(id)
            return next
          })
          toast.error(extractErrorMessage(err, t('common.error')))
        },
      },
    )
  }

  return (
    // Fills what holds it, so the button sits at the foot of a fixed-height dialog.
    <div className="flex flex-1 flex-col gap-4">
      {accounts === null ? (
        <div role="status" aria-label={t('addAccount.chooseAccounts.looking')} className="flex flex-col gap-3">
          <Text type="supporting" color="secondary">{t('addAccount.chooseAccounts.looking')}</Text>
          <Skeleton height={48} />
          <Skeleton height={48} />
        </div>
      ) : accounts.length === 0 ? (
        <Text color="secondary">{t('addAccount.chooseAccounts.none')}</Text>
      ) : (
        <>
          <Text color="secondary">{t('addAccount.chooseAccounts.intro')}</Text>
          <List density="compact" edge="outset" hasDividers>
            {accounts.map((account) => (
              <ListItem
                key={account.id}
                // Nodes, not strings: Astryx cuts a string label or description on one line.
                label={<span>{account.name}</span>}
                // The type and the balance say which account it is when two share a name
                // ("Compte chèques" at two banks); the balance in the account's own currency.
                description={
                  <span>
                    {t(accountTypeLabelKey(account.type))} · {money.amount(account.currentBalance, account.currency)}
                  </span>
                }
                endContent={
                  <Switch
                    label={t('addAccount.chooseAccounts.show', { name: account.name })}
                    isLabelHidden
                    value={shown.get(account.id) ?? !account.hidden}
                    onChange={(visible) => setVisible(account.id, visible)}
                  />
                }
              />
            ))}
          </List>
        </>
      )}
      <div className="mt-auto flex justify-end">
        <Button label={t('addAccount.chooseAccounts.done')} variant="primary" onClick={onDone} />
      </div>
    </div>
  )
}
