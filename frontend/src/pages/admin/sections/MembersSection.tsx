import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Dialog } from '@astryxdesign/core/Dialog'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { Icon } from '@astryxdesign/core/Icon'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { RadioList, RadioListItem } from '@astryxdesign/core/RadioList'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Key, Link as LinkIcon, LinkBreak, ShieldSlash, Trash, UserPlus } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { CopyValue } from '@/components/shared/CopyValue'
import { DialogActions, DialogForm, DialogLayout } from '@/components/shared/DialogForm'
import type { FamilyMemberItem } from '@/features/family/api'
import {
  useCreateMember,
  useCreateUserWithLogin,
  useDeleteMember,
  useFamilyMembers,
  useGenerateActivationLink,
  useResetMemberPassword,
} from '@/features/family/hooks'
import { useAdminForceDisableMfa } from '@/features/mfa/hooks'
import { useSsoInfo } from '@/features/sso/hooks'
import { formatApiError } from '@/lib/errors'
import { useAuthStore } from '@/stores/auth-store'
import { MemberSummary } from './MemberSummary'
import { UnlinkSsoDialog } from './UnlinkSsoDialog'

/** A link for a member to open: the one that activates their access, or a new password's. */
interface MemberLink {
  name: string
  kind: 'activation' | 'reset'
  url: string
}

/**
 * The member a confirmation is about, kept once it is cleared so the title keeps the name while
 * the dialog fades out.
 */
function useLastMember(member: FamilyMemberItem | null) {
  const [last, setLast] = useState(member)
  if (member && member !== last) setLast(member)
  return member ?? last
}

/**
 * The household's members for an administrator: who they are, how they sign in, and what can be
 * done for each (an access, a new password, turning off two-factor, unlinking a provider account,
 * deletion). Adding a member asks whether they get their own access or stay a profile the
 * administrator keeps.
 */
export function MembersSection() {
  const { t } = useTranslation()
  const currentUser = useAuthStore((s) => s.user)
  const { data: members, isLoading } = useFamilyMembers()
  // The provider's own name ("Google") rather than "SSO": the word members know it by.
  const { data: sso } = useSsoInfo()
  const provider = sso?.providerName || 'SSO'
  const deleteMember = useDeleteMember()
  const generateActivation = useGenerateActivationLink()
  const resetPassword = useResetMemberPassword()
  const forceDisableMfa = useAdminForceDisableMfa()

  const [adding, setAdding] = useState(false)
  const [link, setLink] = useState<MemberLink | null>(null)
  const [deleting, setDeleting] = useState<FamilyMemberItem | null>(null)
  const [resettingMfa, setResettingMfa] = useState<FamilyMemberItem | null>(null)
  const [unlinking, setUnlinking] = useState<FamilyMemberItem | null>(null)
  const shownDeleting = useLastMember(deleting)
  const shownResettingMfa = useLastMember(resettingMfa)

  function showLink(member: FamilyMemberItem, kind: MemberLink['kind'], path: string) {
    setLink({ name: member.displayName, kind, url: `${window.location.origin}${path}` })
  }

  function menuItems(m: FamilyMemberItem): DropdownMenuOption[] {
    const isSelf = m.id === currentUser?.memberId
    const access: DropdownMenuOption[] = []
    if (m.managed && !m.activated) {
      access.push({
        label: m.hasLogin ? t('admin.members.regenerateLink') : t('admin.members.createLogin'),
        icon: <Icon icon={LinkIcon} />,
        isDisabled: generateActivation.isPending,
        onClick: () => generateActivation.mutate(m.id, { onSuccess: (d) => showLink(m, 'activation', d.activationLink) }),
      })
    }
    if (m.activated && !isSelf) {
      access.push({
        label: t('admin.members.resetPassword'),
        icon: <Icon icon={Key} />,
        isDisabled: resetPassword.isPending,
        onClick: () => resetPassword.mutate(m.id, { onSuccess: (d) => showLink(m, 'reset', d.resetLink) }),
      })
    }
    // What takes something away from the member comes after a divider, in red.
    const removal: DropdownMenuOption[] = []
    if (m.mfaEnabled && !isSelf) {
      removal.push({ label: t('admin.members.resetMfa'), icon: <Icon icon={ShieldSlash} />, variant: 'destructive', onClick: () => setResettingMfa(m) })
    }
    if (m.ssoLinked && !isSelf) {
      removal.push({ label: t('admin.members.unlinkSso', { provider }), icon: <Icon icon={LinkBreak} />, variant: 'destructive', onClick: () => setUnlinking(m) })
    }
    if (m.managed && !isSelf) {
      removal.push({ label: t('admin.members.delete'), icon: <Icon icon={Trash} />, variant: 'destructive', onClick: () => setDeleting(m) })
    }
    return access.length > 0 && removal.length > 0 ? [...access, { type: 'divider' }, ...removal] : [...access, ...removal]
  }

  return (
    <Card padding={5}>
      <CardHeader
        title={t('admin.members.title')}
        actions={
          <Button
            label={t('admin.members.add')}
            icon={<Icon icon={UserPlus} />}
            variant="primary"
            size="sm"
            onClick={() => setAdding(true)}
            className="picsou-touch-hit"
          />
        }
      />

      {isLoading ? (
        <Skeleton height={64} />
      ) : !members || members.length === 0 ? (
        <Text type="supporting" color="secondary">{t('admin.members.noMembers')}</Text>
      ) : (
        <ul className="divide-y divide-border">
          {members.map((m) => {
            const items = menuItems(m)
            return (
              <li key={m.id} className="flex items-start gap-3 py-4 first:pt-0 last:pb-0">
                <MemberSummary member={m} isSelf={m.id === currentUser?.memberId} provider={provider} />
                {items.length > 0 && (
                  <MoreMenu
                    label={t('common.actionsFor', { name: m.displayName })}
                    items={items}
                    size="sm"
                    alignment="end"
                    presentation="adaptive"
                    className="picsou-touch-hit shrink-0"
                  />
                )}
              </li>
            )
          })}
        </ul>
      )}

      <Dialog isOpen={adding} onOpenChange={(open) => { if (!open) setAdding(false) }} width={520} padding={6} purpose="form">
        {/* Mounted only while open: each opening starts from an empty form. */}
        {adding && (
          <AddMemberForm
            onClose={() => setAdding(false)}
            onCreatedWithLink={(member, path) => {
              setAdding(false)
              showLink(member, 'activation', path)
            }}
          />
        )}
      </Dialog>

      <Dialog isOpen={link !== null} onOpenChange={(open) => { if (!open) setLink(null) }} width={520} padding={6} purpose="info">
        {link && (
          <DialogLayout
            title={t(link.kind === 'activation' ? 'admin.members.activationTitle' : 'admin.members.resetTitle', { name: link.name })}
            subtitle={t(link.kind === 'activation' ? 'admin.members.activationHint' : 'admin.members.resetHint', { name: link.name })}
            onClose={() => setLink(null)}
            footer={
              <DialogActions>
                <Button label={t('common.done')} variant="primary" onClick={() => setLink(null)} className="picsou-touch-hit" />
              </DialogActions>
            }
          >
            <CopyValue value={link.url} copyLabel={t('admin.members.copyLink')} />
          </DialogLayout>
        )}
      </Dialog>

      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(o) => {
          if (!o && !deleteMember.isPending) {
            setDeleting(null)
            deleteMember.reset()
          }
        }}
        title={t('admin.members.deleteConfirmTitle', { name: shownDeleting?.displayName ?? '' })}
        description={t('admin.members.deleteConfirmDesc')}
        confirmLabel={t('admin.members.delete')}
        onConfirm={() => {
          if (deleting) deleteMember.mutate(deleting.id, { onSuccess: () => setDeleting(null) })
        }}
        loading={deleteMember.isPending}
        error={deleteMember.isError ? formatApiError(deleteMember.error, t) : undefined}
        variant="destructive"
        // A member who signed in owns private data: retyping their name guards against a slip.
        confirmPhrase={shownDeleting?.activated ? shownDeleting.displayName : undefined}
      />

      <ConfirmDialog
        open={resettingMfa !== null}
        onOpenChange={(o) => {
          if (!o && !forceDisableMfa.isPending) {
            setResettingMfa(null)
            forceDisableMfa.reset()
          }
        }}
        title={t('admin.members.resetMfaConfirmTitle', { name: shownResettingMfa?.displayName ?? '' })}
        description={t('admin.members.resetMfaConfirmDesc')}
        confirmLabel={t('admin.members.resetMfa')}
        onConfirm={() => {
          if (resettingMfa) forceDisableMfa.mutate(resettingMfa.id, { onSuccess: () => setResettingMfa(null) })
        }}
        loading={forceDisableMfa.isPending}
        error={forceDisableMfa.isError ? formatApiError(forceDisableMfa.error, t) : undefined}
        variant="destructive"
      />

      <UnlinkSsoDialog member={unlinking} provider={provider} onClose={() => setUnlinking(null)} />
    </Card>
  )
}

type Access = 'login' | 'managed'

function AddMemberForm({
  onClose,
  onCreatedWithLink,
}: {
  onClose: () => void
  onCreatedWithLink: (member: FamilyMemberItem, activationPath: string) => void
}) {
  const { t } = useTranslation()
  const createWithLogin = useCreateUserWithLogin()
  const createManaged = useCreateMember()
  const [name, setName] = useState('')
  const [access, setAccess] = useState<Access>('login')
  // Add stays pressable: an empty name is said under the field once pressed.
  const [attempted, setAttempted] = useState(false)
  const nameMissing = name.trim() === ''
  // The name first, but not on a phone: its keyboard would hide the choice under it.
  const [coarsePointer] = useState(() => window.matchMedia('(pointer: coarse)').matches)
  const mutation = access === 'login' ? createWithLogin : createManaged

  function submit() {
    const displayName = name.trim()
    if (!displayName) {
      setAttempted(true)
      return
    }
    if (access === 'login') {
      createWithLogin.mutate({ displayName }, { onSuccess: ({ member, activationLink }) => onCreatedWithLink(member, activationLink) })
    } else {
      createManaged.mutate({ displayName }, { onSuccess: onClose })
    }
  }

  return (
    <DialogForm
      title={t('admin.members.add')}
      subtitle={t('admin.members.addDescription')}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('common.add')}
      submitting={mutation.isPending}
      error={mutation.isError ? formatApiError(mutation.error, t) : null}
    >
      <TextInput
        label={t('admin.members.displayName')}
        value={name}
        onChange={setName}
        width="100%"
        hasAutoFocus={!coarsePointer}
        status={attempted && nameMissing ? { type: 'error', message: t('admin.members.nameRequired') } : undefined}
        {...({ maxLength: 100 } as Record<string, unknown>)}
      />
      {/* Each choice's radio on its label: Astryx centres it on the label and the two-line hint. */}
      <RadioList
        label={t('admin.members.accessLabel')}
        value={access}
        onChange={(value) => setAccess(value as Access)}
        containerClassName="[&_.astryx-item]:items-start"
      >
        <RadioListItem value="login" label={t('admin.members.accessLogin')} description={t('admin.members.accessLoginHint')} />
        <RadioListItem value="managed" label={t('admin.members.accessManaged')} description={t('admin.members.accessManagedHint')} />
      </RadioList>
    </DialogForm>
  )
}
