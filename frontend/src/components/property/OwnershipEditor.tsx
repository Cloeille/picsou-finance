import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { PencilSimple, Warning } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { DialogForm } from '@/components/shared/DialogForm'
import { NumericField } from '@/components/shared/NumericInput'
import { useOwnership, useUpdateOwnership } from '@/features/accounts/hooks'
import { useFamilyMembers } from '@/features/family/hooks'
import { useAuthStore } from '@/stores/auth-store'
import { formatApiError } from '@/lib/errors'
import { cn, editableAmount, formatShare, localeFromLanguage, parseAmount } from '@/lib/utils'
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
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const update = useUpdateOwnership()

  // Shown as typed: "33,33" in French, not "33.33".
  const [shares, setShares] = useState<Record<number, string>>(() =>
    Object.fromEntries(ownership.shares.map(s => [s.memberId, editableAmount(s.sharePercent, locale)])))

  const total = Object.values(shares)
    .map(v => (v === '' ? 0 : parseAmount(v) || 0))
    .reduce((a, b) => a + b, 0)
  const unassigned = 100 - total
  const overAllocated = total > 100

  const save = () => {
    // The overrun is already said under the total, as it is typed: Save stays pressable and
    // sends nothing until it is fixed.
    if (overAllocated) return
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
    <DialogForm
      title={t('property.ownership.edit')}
      subtitle={t('property.ownership.hint')}
      onClose={onClose}
      onSubmit={save}
      submitLabel={t('common.save')}
      submitting={update.isPending}
      error={update.isError ? formatApiError(update.error, t, 'property.ownership.saveError') : null}
    >
      <div className="flex flex-col gap-4">
        <ul className="flex flex-col gap-2">
          {rows.map(member => (
            <li key={member.id} className="flex items-center gap-3">
              <MemberDot color={member.avatarColor} />
              {/* The name is the field's label, drawn beside it as in the list on the page. */}
              <Text className="min-w-0 flex-1" aria-hidden>{member.displayName}</Text>
              <NumericField
                label={member.displayName}
                isLabelHidden
                value={shares[member.id] ?? ''}
                onChange={value => setShares(prev => ({ ...prev, [member.id]: value }))}
                width="6rem"
              />
              <Text color="secondary" aria-hidden>%</Text>
            </li>
          ))}
        </ul>

        <div className="flex items-center justify-between gap-3 border-t border-border pt-3">
          <Text color="secondary">{t('property.ownership.total')}</Text>
          {/* An overrun is the one red here: the split cannot be saved until it is fixed. */}
          <Text weight="medium" hasTabularNumbers color={overAllocated ? 'inherit' : undefined} className={cn(overAllocated && 'text-destructive')}>
            {formatShare(total)}
          </Text>
        </div>

        {overAllocated ? (
          <Text role="alert" color="inherit" className="flex items-center gap-2 text-destructive">
            <Icon icon={Warning} />
            {t('property.ownership.overAllocated')}
          </Text>
        ) : unassigned > 0.01 ? (
          <Text type="supporting" color="secondary">
            {t('property.ownership.unassigned', { percent: formatShare(unassigned) })}
          </Text>
        ) : null}
      </div>
    </DialogForm>
  )
}
