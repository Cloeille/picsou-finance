import { useTranslation } from 'react-i18next'
import { Avatar } from '@astryxdesign/core/Avatar'
import { Badge } from '@astryxdesign/core/Badge'
import { Text } from '@astryxdesign/core/Text'
import type { FamilyMemberItem } from '@/features/family/api'

type Status = 'statusAdmin' | 'statusActive' | 'statusPending' | 'statusManaged'

function memberStatus(m: FamilyMemberItem): Status {
  if (!m.managed) return 'statusAdmin'
  if (m.activated) return 'statusActive'
  return m.hasLogin ? 'statusPending' : 'statusManaged'
}

/**
 * Who a member is and how they reach Picsou: their name and state, then their login and the ways
 * they sign in, or why they have none. The leading part of a member row.
 */
export function MemberSummary({ member: m, isSelf, provider }: { member: FamilyMemberItem; isSelf: boolean; provider: string }) {
  const { t } = useTranslation()
  const status = memberStatus(m)
  const label = (key: string) => t('common.labelColon', { label: t(key) })

  const methods = [m.hasPassword && t('admin.members.methodPassword'), m.ssoLinked && provider].filter(Boolean)
  const lines: string[] = []
  if (status === 'statusManaged') lines.push(t('admin.members.managedHint'))
  if (status === 'statusPending') lines.push(t('admin.members.pendingHint'))
  if (m.loginName) lines.push(`${label('admin.members.loginLabel')} ${m.loginName}`)
  if (methods.length > 0) lines.push(`${label('admin.members.signInLabel')} ${methods.join(', ')}`)
  if (m.mfaEnabled) lines.push(t('admin.members.mfaOn'))

  return (
    <div className="flex min-w-0 flex-1 items-start gap-3">
      {/* The same avatar as the sidebar's: the member's initials, not a colour of their own. */}
      <Avatar name={m.displayName} size={32} shape="rounded" tooltip={false} />
      <div className="flex min-w-0 flex-col gap-0.5">
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <Text weight="medium" className="break-words">{m.displayName}</Text>
          {isSelf && <Text type="supporting" color="secondary">{t('admin.members.you')}</Text>}
          {/* Green only for an access in use; the other states are neither good nor bad news. */}
          <Badge variant={status === 'statusActive' ? 'success' : 'neutral'} label={t(`admin.members.${status}`)} />
        </span>
        {lines.length > 0 && (
          <Text type="supporting" color="secondary" className="break-words">
            {lines.map((line) => (
              <span key={line} className="block">{line}</span>
            ))}
          </Text>
        )}
      </div>
    </div>
  )
}
