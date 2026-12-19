import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Icon } from '@astryxdesign/core/Icon'
import type { DropdownMenuItemData } from '@astryxdesign/core/DropdownMenu'
import { PushPin, PushPinSlash } from '@phosphor-icons/react'
import { useSetDashboardPinned } from '@/features/accounts/hooks'
import { extractErrorMessage } from '@/lib/errors'
import type { Account } from '@/types/api'

/**
 * The account page's menu entry that pins the account to the viewer's own home page, or unpins
 * it (issue #805). Display-only. It used to be a button of its own beside Edit, with a star
 * whose fill was the only sign of its state; in the menu its label says what it will do.
 */
export function usePinToDashboardItem(account: Pick<Account, 'id' | 'dashboardPinned'>): DropdownMenuItemData {
  const { t } = useTranslation()
  const setPinned = useSetDashboardPinned()
  const pinned = account.dashboardPinned === true

  return {
    label: t(pinned ? 'accounts.unpinFromDashboard' : 'accounts.pinToDashboard'),
    icon: <Icon icon={pinned ? PushPinSlash : PushPin} />,
    isDisabled: setPinned.isPending,
    onClick: () =>
      setPinned.mutate(
        { id: account.id, pinned: !pinned },
        { onError: (err) => toast.error(extractErrorMessage(err, t('common.error'))) },
      ),
  }
}
