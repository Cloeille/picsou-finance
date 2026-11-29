import { useTranslation } from 'react-i18next'
import { Star } from '@phosphor-icons/react'
import { useSetDashboardPinned } from '@/features/accounts/hooks'
import { Button } from '@/components/ui/button'
import type { Account } from '@/types/api'

/** Pins the account to the viewer's own dashboard, or unpins it (issue #805). Display-only. */
export function PinToDashboardButton({ account }: { account: Pick<Account, 'id' | 'dashboardPinned'> }) {
  const { t } = useTranslation()
  const setPinned = useSetDashboardPinned()
  const pinned = account.dashboardPinned === true

  return (
    <Button
      variant="outline"
      size="sm"
      aria-pressed={pinned}
      disabled={setPinned.isPending}
      onClick={() => setPinned.mutate({ id: account.id, pinned: !pinned })}
    >
      <Star className="size-3.5" weight={pinned ? 'fill' : 'regular'} aria-hidden="true" />
      {t(pinned ? 'accounts.unpinFromDashboard' : 'accounts.pinToDashboard')}
    </Button>
  )
}
