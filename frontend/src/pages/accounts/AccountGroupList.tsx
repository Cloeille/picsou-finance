import { Fragment } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { IconButton } from '@astryxdesign/core/IconButton'
import { List } from '@astryxdesign/core/List'
import { Text } from '@astryxdesign/core/Text'
import { CaretDown, CaretUp, Eye, EyeSlash } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { cn } from '@/lib/utils'
import { assetGroupLabelKey } from '@/features/accounts/asset-groups'
import type { Account, PeerLoanOverviewEntry } from '@/types/api'
import type { AccountListGroup } from './account-list'
import { AccountRow, PocketRow } from './AccountRow'

interface ArrangeProps {
  /** Moves an account a place up or down inside its group. */
  onMove: (accountId: number, step: -1 | 1) => void
  onToggleCollapsed: (account: Account) => void
  isPending: boolean
}

interface AccountGroupListProps {
  groups: readonly AccountListGroup[]
  /** Group headings and totals, on the unfiltered list. A filtered list is one group, totalled above it. */
  showHeadings: boolean
  /** The loans to relatives by account id: their state and progress go on their rows. */
  peerLoans: ReadonlyMap<number, PeerLoanOverviewEntry>
  /** Present while the member arranges the list. */
  arrange?: ArrangeProps
}

/**
 * The member's accounts, one card per family (current accounts, savings, investments...), each
 * account one row: its mark, its name, its type and bank, its amount. The old grid gave each
 * account a card of five lines, cut long names and repeated a green sync date on every card.
 */
export function AccountGroupList({ groups, showHeadings, peerLoans, arrange }: AccountGroupListProps) {
  const { t } = useTranslation()
  const money = useMoney()

  return (
    // Two columns once the page is wide enough, read down the first then the second, so a row
    // never stretches a name and its amount a screen apart. Each card stays whole in its column.
    // A single group (a type's tab) takes the whole width: alone in the first column, it left
    // the second one empty beside it.
    <div className="@container">
      <div
        className={cn(
          '-mb-4 [&>*]:mb-4 [&>*]:break-inside-avoid',
          groups.length > 1 && '@min-[65rem]:columns-2 @min-[65rem]:gap-4',
        )}
      >
        {groups.map(({ group, total, entries }) => {
          // A group of one type (every current account is a current account) needs no type line.
          const showType = new Set(entries.map(({ account }) => account.type)).size > 1
          return (
            <Card key={group} padding={5}>
              <List
                className="picsou-list-ends-card"
                density="compact"
                edge="outset"
                hasDividers
                header={
                  showHeadings ? (
                    <div className="mb-1 flex items-baseline justify-between gap-3">
                      <Heading level={2}>{t(assetGroupLabelKey(group))}</Heading>
                      <Text weight="medium" hasTabularNumbers>
                        {money.amount(total)}
                      </Text>
                    </div>
                  ) : undefined
                }
              >
                {entries.map(({ account, pockets }, index) => (
                  <Fragment key={account.id}>
                    <AccountRowWithControls
                      account={account}
                      showType={showType}
                      peerLoan={peerLoans.get(account.id)}
                      isFirst={index === 0}
                      isLast={index === entries.length - 1}
                      arrange={arrange}
                    />
                    {/* A wallet's pockets follow it; while arranging they stay out of the way. */}
                    {!arrange && pockets.map((pocket) => <PocketRow key={pocket.id} pocket={pocket} />)}
                  </Fragment>
                ))}
              </List>
            </Card>
          )
        })}
      </div>
    </div>
  )
}

function AccountRowWithControls({
  account,
  showType,
  peerLoan,
  isFirst,
  isLast,
  arrange,
}: {
  account: Account
  showType: boolean
  peerLoan?: PeerLoanOverviewEntry
  isFirst: boolean
  isLast: boolean
  arrange?: ArrangeProps
}) {
  const { t } = useTranslation()
  if (!arrange) return <AccountRow account={account} showType={showType} peerLoan={peerLoan} />

  const collapsed = account.listCollapsed
  return (
    <AccountRow
      account={account}
      showType={showType}
      peerLoan={peerLoan}
      faded={collapsed}
      controls={
        <span className="flex items-center gap-1">
          <IconButton
            label={t('accounts.moveUp')}
            icon={<Icon icon={CaretUp} />}
            variant="ghost"
            size="sm"
            isDisabled={isFirst || arrange.isPending}
            onClick={() => arrange.onMove(account.id, -1)}
          />
          <IconButton
            label={t('accounts.moveDown')}
            icon={<Icon icon={CaretDown} />}
            variant="ghost"
            size="sm"
            isDisabled={isLast || arrange.isPending}
            onClick={() => arrange.onMove(account.id, 1)}
          />
          <IconButton
            label={t(collapsed ? 'accounts.expandAccount' : 'accounts.collapseAccount')}
            icon={<Icon icon={collapsed ? EyeSlash : Eye} />}
            variant="ghost"
            size="sm"
            aria-pressed={collapsed}
            isDisabled={arrange.isPending}
            onClick={() => arrange.onToggleCollapsed(account)}
          />
        </span>
      }
    />
  )
}
