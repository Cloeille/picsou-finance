import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { PencilSimple, Warning } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Dialog, DialogHeader } from '@astryxdesign/core/Dialog'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { Layout, LayoutContent, LayoutFooter } from '@astryxdesign/core/Layout'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { Label } from '@/components/ui/label'
import { NumericInput } from '@/components/shared/NumericInput'
import { useOwnership, useUpdateOwnership } from '@/features/accounts/hooks'
import { useFamilyMembers } from '@/features/family/hooks'
import { useAuthStore } from '@/stores/auth-store'
import { formatApiError } from '@/lib/errors'
import { cn, formatShare, parseAmount } from '@/lib/utils'
import type { Ownership } from '@/types/api'

interface OwnershipEditorProps {
  accountId: number
  /** Only the account's owner may change the split. */
  canEdit: boolean
}

interface Row {
  id: number
  displayName: string
  avatarColor: string
}

/**
 * Who holds a property (or its mortgage), and in what share.
 *
 * <p>The page reads the split; changing it opens a dialog with its own Save. A form with its own
 * Save button in the middle of the page, under the page's own actions, left two places to save
 * and one of them easy to miss.
 *
 * <p>The total may legitimately be under 100%: the remainder is held by someone outside
 * Picsou — a sibling in an indivision, an SCI — and belongs in nobody's net worth. It is
 * shown rather than quietly folded into the owner's share, which would invent money.
 */
export function OwnershipEditor({ accountId, canEdit }: OwnershipEditorProps) {
  const { t } = useTranslation()
  const { data, isLoading } = useOwnership(accountId)
  const [editing, setEditing] = useState(false)

  // `/family/members` is admin-only and answers 403 otherwise, which the global interceptor
  // turns into an /error/403 redirect. So the roster is only fetched for admins; a non-admin
  // owner still adjusts the members already in the split, they just cannot add a new one.
  const isAdmin = useAuthStore(s => s.user?.role) === 'ADMIN'
  const { data: roster = [] } = useFamilyMembers({ enabled: isAdmin && canEdit })

  if (isLoading) {
    return (
      <Card padding={5}>
        <Skeleton height={96} />
      </Card>
    )
  }
  if (!data) return null

  // Admins pick from the whole family; everyone else edits the holders already recorded.
  const rows: Row[] = isAdmin && roster.length > 0
    ? roster.map(m => ({ id: m.id, displayName: m.displayName, avatarColor: m.avatarColor }))
    : data.shares.map(s => ({ id: s.memberId, displayName: s.displayName, avatarColor: s.avatarColor }))

  // Remounting on the loaded split seeds the inputs from it, instead of syncing server data
  // into local state through an effect (docs/conventions/frontend.md).
  const seed = data.shares.map(s => `${s.memberId}:${s.sharePercent}`).join(',')

  return (
    <Card padding={5}>
      <List
        density="compact"
        edge="outset"
        hasDividers
        header={
          <div className="flex items-center justify-between gap-3">
            <Heading level={2}>{t('property.ownership.title')}</Heading>
            {canEdit && (
              // "Modifier" as the page header's is: the accessible name says which one this is.
              <Button
                label={t('property.ownership.edit')}
                variant="ghost"
                size="sm"
                icon={<Icon icon={PencilSimple} />}
                onClick={() => setEditing(true)}
              >
                {t('common.edit')}
              </Button>
            )}
          </div>
        }
      >
        {data.shares.map(share => (
          <ListItem
            key={share.memberId}
            startContent={<MemberDot color={share.avatarColor} />}
            label={<span>{share.displayName}</span>}
            endContent={<Text weight="medium" hasTabularNumbers>{formatShare(share.sharePercent)}</Text>}
          />
        ))}
      </List>
      {data.unassigned > 0.01 && (
        <Text type="supporting" color="secondary" className="mt-3 block">
          {t('property.ownership.unassigned', { percent: formatShare(data.unassigned) })}
        </Text>
      )}

      {canEdit && (
        <Dialog isOpen={editing} onOpenChange={setEditing} width={480} padding={6} purpose="form">
          {editing && (
            <OwnershipForm
              key={`${accountId}-${seed}`}
              accountId={accountId}
              ownership={data}
              rows={rows}
              onClose={() => setEditing(false)}
            />
          )}
        </Dialog>
      )}
    </Card>
  )
}

function MemberDot({ color }: { color: string }) {
  return <span className="block size-3 shrink-0 rounded-full" style={{ backgroundColor: color }} aria-hidden />
}

function OwnershipForm({ accountId, ownership, rows, onClose }: {
  accountId: number
  ownership: Ownership
  rows: Row[]
  onClose: () => void
}) {
  const { t } = useTranslation()
  const update = useUpdateOwnership()

  const [shares, setShares] = useState<Record<number, string>>(() =>
    Object.fromEntries(ownership.shares.map(s => [s.memberId, String(s.sharePercent)])))

  const total = Object.values(shares)
    .map(v => (v === '' ? 0 : parseAmount(v) || 0))
    .reduce((a, b) => a + b, 0)
  const unassigned = 100 - total
  const overAllocated = total > 100

  const save = () => {
    update.mutate(
      {
        id: accountId,
        data: {
          shares: Object.entries(shares)
            .map(([memberId, value]) => ({
              memberId: Number(memberId),
              sharePercent: value === '' ? 0 : parseAmount(value) || 0,
            }))
            // A zero share means "not a holder", which is expressed by absence, not by a row.
            .filter(s => s.sharePercent > 0),
        },
      },
      { onSuccess: onClose },
    )
  }

  return (
    <Layout
      header={
        <DialogHeader
          title={t('property.ownership.edit')}
          subtitle={t('property.ownership.hint')}
          onOpenChange={(open) => { if (!open) onClose() }}
        />
      }
      content={
        <LayoutContent>
          <div className="flex flex-col gap-4">
            <div className="flex flex-col gap-2">
              {rows.map(member => (
                <div key={member.id} className="flex items-center gap-3">
                  <MemberDot color={member.avatarColor} />
                  <Label htmlFor={`share-${member.id}`} className="min-w-0 flex-1">
                    {member.displayName}
                  </Label>
                  <div className="flex w-28 items-center gap-1">
                    <NumericInput
                      id={`share-${member.id}`}
                      value={shares[member.id] ?? ''}
                      onChange={e => setShares(prev => ({ ...prev, [member.id]: e.target.value }))}
                    />
                    <span className="text-sm text-muted-foreground">%</span>
                  </div>
                </div>
              ))}
            </div>

            <div className="flex items-center justify-between border-t pt-3 text-sm">
              <span className="text-muted-foreground">{t('property.ownership.total')}</span>
              <span className={cn('font-medium tabular-nums', overAllocated && 'text-destructive')}>
                {formatShare(total)}
              </span>
            </div>

            {/* An overrun is the one red here: the split cannot be saved until it is fixed. */}
            {overAllocated && (
              <p role="alert" className="flex items-center gap-2 text-sm text-destructive">
                <Warning className="size-4 shrink-0" aria-hidden />
                {t('property.ownership.overAllocated')}
              </p>
            )}

            {!overAllocated && unassigned > 0.01 && (
              <Text type="supporting" color="secondary">
                {t('property.ownership.unassigned', { percent: formatShare(unassigned) })}
              </Text>
            )}

            {update.isError && (
              <p role="alert" className="text-sm text-destructive">
                {formatApiError(update.error, t, 'property.ownership.saveError')}
              </p>
            )}
          </div>
        </LayoutContent>
      }
      footer={
        <LayoutFooter>
          {/* Side by side from 640 px; below, stacked at full width with Save on top, under the
              thumb, as in the other dialogs. */}
          <div className="flex flex-col-reverse gap-3 sm:flex-row sm:justify-end [&>*]:w-full sm:[&>*]:w-auto">
            <Button label={t('common.cancel')} variant="secondary" onClick={onClose} className="picsou-touch-hit" />
            <Button
              label={t('common.save')}
              variant="primary"
              isDisabled={overAllocated}
              isLoading={update.isPending}
              onClick={save}
              className="picsou-touch-hit"
            />
          </div>
        </LayoutFooter>
      }
    />
  )
}
