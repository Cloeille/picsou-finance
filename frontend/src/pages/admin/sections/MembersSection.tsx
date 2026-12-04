import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link as LinkIcon, Key, Trash, Copy, Check, DotsThree, ShieldSlash, LinkBreak, UserPlus } from '@phosphor-icons/react'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Input } from '@/components/ui/input'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { formatApiError } from '@/lib/errors'
import { useAuthStore } from '@/stores/auth-store'
import type { FamilyMemberItem } from '@/features/family/api'
import {
  useFamilyMembers,
  useCreateUserWithLogin,
  useDeleteMember,
  useGenerateActivationLink,
  useResetMemberPassword,
} from '@/features/family/hooks'
import { useAdminForceDisableMfa } from '@/features/mfa/hooks'
import { MemberSummary } from './MemberSummary'
import { UnlinkSsoDialog } from './UnlinkSsoDialog'

type GeneratedLink = { memberId: number; url: string } | null

export function MembersSection() {
  const { t } = useTranslation()
  const currentUser = useAuthStore((s) => s.user)
  const { data: members, isLoading } = useFamilyMembers()
  const createUser = useCreateUserWithLogin()
  const deleteMember = useDeleteMember()
  const generateActivation = useGenerateActivationLink()
  const resetPassword = useResetMemberPassword()
  const forceDisableMfa = useAdminForceDisableMfa()

  const [newName, setNewName] = useState('')
  const [link, setLink] = useState<GeneratedLink>(null)
  const [copied, setCopied] = useState(false)
  const [deletingId, setDeletingId] = useState<number | null>(null)
  const [resetMfaId, setResetMfaId] = useState<number | null>(null)
  const [unlinkSsoMember, setUnlinkSsoMember] = useState<FamilyMemberItem | null>(null)

  function showLink(memberId: number, path: string) {
    setLink({ memberId, url: `${window.location.origin}${path}` })
    setCopied(false)
  }

  function handleCreateUser() {
    const displayName = newName.trim()
    if (!displayName) return
    createUser.mutate(
      { displayName },
      {
        onSuccess: ({ member, activationLink }) => {
          showLink(member.id, activationLink)
          setNewName('')
        },
      },
    )
  }

  async function handleCopy() {
    if (!link) return
    try {
      await navigator.clipboard.writeText(link.url)
      setCopied(true)
      setTimeout(() => setCopied(false), 1500)
    } catch {
      /* clipboard may be unavailable in non-https dev contexts; user can select-copy */
    }
  }

  function handleConfirmDelete() {
    if (deletingId == null) return
    deleteMember.mutate(deletingId, {
      onSuccess: () => setDeletingId(null),
    })
  }

  function handleConfirmResetMfa() {
    if (resetMfaId == null) return
    forceDisableMfa.mutate(resetMfaId, {
      onSuccess: () => setResetMfaId(null),
    })
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle className="text-base font-semibold">
          {t('admin.members.title')}
        </CardTitle>
        <CardDescription>{t('admin.members.description')}</CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <div className="flex flex-col gap-2 sm:flex-row">
          <Input
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Enter') handleCreateUser() }}
            placeholder={t('admin.members.createUserPlaceholder')}
            disabled={createUser.isPending}
          />
          <Button
            onClick={handleCreateUser}
            disabled={!newName.trim() || createUser.isPending}
            className="shrink-0"
          >
            <UserPlus className="size-4" />
            {t('admin.members.createUser')}
          </Button>
        </div>

        {isLoading ? (
          <p className="text-sm text-muted-foreground">{t('admin.members.loading')}</p>
        ) : !members || members.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('admin.members.noMembers')}</p>
        ) : (
          <ul className="@container divide-y rounded-lg border">
            {members.map((m) => {
              const isSelf = m.id === currentUser?.memberId
              const canManageLogin = m.managed && !m.activated
              const canResetPassword = m.activated && !isSelf
              const canResetMfa = m.mfaEnabled && !isSelf
              const canUnlinkSso = m.ssoLinked && !isSelf
              const canDelete = !isSelf && m.managed
              const hasPrimaryActions = canManageLogin || canResetPassword
              const hasDestructiveActions = canResetMfa || canUnlinkSso || canDelete

              return (
                <li
                  key={m.id}
                  className="flex items-center justify-between gap-3 p-3"
                >
                  <MemberSummary member={m} isSelf={isSelf} />

                  {(hasPrimaryActions || hasDestructiveActions) && (
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          className="shrink-0 text-muted-foreground hover:text-foreground"
                          aria-label={t('common.actionsFor', { name: m.displayName })}
                        >
                          <DotsThree className="size-4" aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        {canManageLogin && (
                          <DropdownMenuItem
                            disabled={generateActivation.isPending}
                            onSelect={() => {
                              generateActivation.mutate(m.id, {
                                onSuccess: (d) => showLink(m.id, d.activationLink),
                              })
                            }}
                          >
                            <LinkIcon className="size-4" aria-hidden="true" />
                            {m.hasLogin
                              ? t('admin.members.regenerateLink')
                              : t('admin.members.createLogin')}
                          </DropdownMenuItem>
                        )}
                        {canResetPassword && (
                          <DropdownMenuItem
                            disabled={resetPassword.isPending}
                            onSelect={() => {
                              resetPassword.mutate(m.id, {
                                onSuccess: (d) => showLink(m.id, d.resetLink),
                              })
                            }}
                          >
                            <Key className="size-4" aria-hidden="true" />
                            {t('admin.members.resetPassword')}
                          </DropdownMenuItem>
                        )}
                        {hasPrimaryActions && hasDestructiveActions && <DropdownMenuSeparator />}
                        {canResetMfa && (
                          <DropdownMenuItem
                            variant="destructive"
                            onSelect={() => setResetMfaId(m.id)}
                          >
                            <ShieldSlash className="size-4" aria-hidden="true" />
                            {t('admin.members.resetMfa')}
                          </DropdownMenuItem>
                        )}
                        {canUnlinkSso && (
                          <DropdownMenuItem
                            variant="destructive"
                            onSelect={() => setUnlinkSsoMember(m)}
                          >
                            <LinkBreak className="size-4" aria-hidden="true" />
                            {t('admin.members.unlinkSso')}
                          </DropdownMenuItem>
                        )}
                        {canDelete && (
                          <DropdownMenuItem
                            variant="destructive"
                            onSelect={() => setDeletingId(m.id)}
                          >
                            <Trash className="size-4" aria-hidden="true" />
                            {t('admin.members.delete')}
                          </DropdownMenuItem>
                        )}
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )}
                </li>
              )
            })}
          </ul>
        )}

        {link && (
          <div className="rounded-lg border bg-muted p-3 space-y-2">
            <p className="text-sm font-medium">{t('admin.members.linkLabel')}</p>
            <div className="flex flex-col gap-2 sm:flex-row sm:items-center">
              <code className="flex-1 break-all rounded-xl bg-background px-3 py-2 text-sm">
                {link.url}
              </code>
              <Button size="sm" variant="outline" onClick={handleCopy}>
                {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
                {copied ? t('admin.members.copied') : t('admin.members.copyLink')}
              </Button>
            </div>
          </div>
        )}
      </CardContent>

      <ConfirmDialog
        open={deletingId !== null}
        onOpenChange={(o) => {
          if (!o && !deleteMember.isPending) {
            setDeletingId(null)
            deleteMember.reset()
          }
        }}
        title={t('admin.members.deleteConfirmTitle')}
        description={t('admin.members.deleteConfirmDesc')}
        onConfirm={handleConfirmDelete}
        loading={deleteMember.isPending}
        error={deleteMember.isError ? formatApiError(deleteMember.error, t) : undefined}
        variant="destructive"
        // Activated members own private data; require retyping their name.
        confirmPhrase={
          members?.find((m) => m.id === deletingId)?.activated
            ? members.find((m) => m.id === deletingId)?.displayName
            : undefined
        }
      />

      <ConfirmDialog
        open={resetMfaId !== null}
        onOpenChange={(o) => {
          if (!o && !forceDisableMfa.isPending) {
            setResetMfaId(null)
            forceDisableMfa.reset()
          }
        }}
        title={t('admin.members.resetMfaConfirmTitle')}
        description={t('admin.members.resetMfaConfirmDesc')}
        onConfirm={handleConfirmResetMfa}
        loading={forceDisableMfa.isPending}
        error={forceDisableMfa.isError ? formatApiError(forceDisableMfa.error, t) : undefined}
        variant="destructive"
      />

      <UnlinkSsoDialog member={unlinkSsoMember} onClose={() => setUnlinkSsoMember(null)} />
    </Card>
  )
}
