import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Avatar } from '@astryxdesign/core/Avatar'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Icon } from '@astryxdesign/core/Icon'
import { List, ListItem } from '@astryxdesign/core/List'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Camera, PencilSimple, Trash } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { DialogForm } from '@/components/shared/DialogForm'
import { authApi } from '@/features/auth/api'
import { getErrorStatus } from '@/lib/errors'
import { resizeProfilePhoto } from '@/lib/image-avatar'
import { useWidthTier } from '@/hooks/use-width-tier'
import { useAppStore } from '@/stores/app-store'
import { useAuthStore } from '@/stores/auth-store'

/**
 * The member's account: the photo beside their name, kept on this device, and the username they
 * sign in with. Signing out lives in the account menu, beside the name, on every page.
 */
export function AccountCard() {
  const { t } = useTranslation()
  const user = useAuthStore((s) => s.user)
  const profilePhotos = useAppStore((s) => s.profilePhotos)
  const setProfilePhoto = useAppStore((s) => s.setProfilePhoto)
  const photoInput = useRef<HTMLInputElement>(null)
  const [photoError, setPhotoError] = useState<string | null>(null)
  const [editingUsername, setEditingUsername] = useState(false)
  // On a phone the photo's button keeps only its icon, or the hint beside it would wrap a word a line.
  const [cardRef, tier] = useWidthTier<HTMLDivElement>()

  const photoKey = user?.memberId != null ? String(user.memberId) : 'self'
  const photo = profilePhotos[photoKey]
  const name = user?.displayName || user?.username || ''

  async function pickPhoto(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0]
    // Cleared so picking the same file again still fires a change.
    e.target.value = ''
    if (!file) return
    setPhotoError(null)
    try {
      setProfilePhoto(photoKey, await resizeProfilePhoto(file))
    } catch {
      setPhotoError(t('settings.profilePhotoInvalid'))
    }
  }

  function removePhoto() {
    const previous = photo
    setPhotoError(null)
    setProfilePhoto(photoKey, null)
    // Kept on this device only, so a slip would lose it for good without the way back.
    toast(t('settings.profilePhotoRemoved'), {
      action: { label: t('common.undo'), onClick: () => setProfilePhoto(photoKey, previous ?? null) },
    })
  }

  return (
    <Card padding={5}>
      <div ref={cardRef}>
        <CardHeader title={t('settings.account')} />
        <List edge="outset" hasDividers>
          <ListItem
            startContent={<Avatar name={name || 'P'} src={photo} size={40} shape="rounded" tooltip={false} />}
            label={<span>{t('settings.profilePhoto')}</span>}
            description={
              photoError ? (
                <Text role="alert" color="inherit" className="text-destructive">{photoError}</Text>
              ) : (
                <span>{t('settings.profilePhotoHint')}</span>
              )
            }
            endContent={
              <div className="flex shrink-0 items-center gap-2">
                {photo && (
                  <Button
                    label={t('settings.profilePhotoRemove')}
                    icon={<Icon icon={Trash} />}
                    isIconOnly
                    variant="ghost"
                    size="sm"
                    className="picsou-touch-hit"
                    onClick={removePhoto}
                  />
                )}
                <Button
                  label={photo ? t('settings.profilePhotoChange') : t('settings.profilePhotoUpload')}
                  icon={<Icon icon={Camera} />}
                  isIconOnly={tier === 'narrow'}
                  variant="secondary"
                  size="sm"
                  className="picsou-touch-hit"
                  onClick={() => photoInput.current?.click()}
                />
                <input ref={photoInput} type="file" accept="image/*" className="hidden" onChange={(e) => void pickPhoto(e)} />
              </div>
            }
          />
          <ListItem
            label={<span>{t('settings.username')}</span>}
            description={<span className="break-all">{user?.username}</span>}
            endContent={
              <Button
                label={t('common.edit')}
                icon={<Icon icon={PencilSimple} />}
                variant="secondary"
                size="sm"
                className="picsou-touch-hit"
                onClick={() => setEditingUsername(true)}
              />
            }
          />
        </List>

        <Dialog isOpen={editingUsername} onOpenChange={setEditingUsername} width={480} padding={6} purpose="form">
          {editingUsername && <UsernameFields current={user?.username ?? ''} onClose={() => setEditingUsername(false)} />}
        </Dialog>
      </div>
    </Card>
  )
}

const USERNAME_PATTERN = /^[a-zA-Z0-9._-]+$/

function UsernameFields({ current, onClose }: { current: string; onClose: () => void }) {
  const { t } = useTranslation()
  const setUsername = useAuthStore((s) => s.setUsername)
  const [value, setValue] = useState(current)
  const [fieldError, setFieldError] = useState<string | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)

  async function submit() {
    const trimmed = value.trim()
    if (trimmed === current) return onClose()
    // The same rules as the server's, said before the round trip.
    if (trimmed.length < 3) return setFieldError(t('settings.usernameTooShort'))
    if (!USERNAME_PATTERN.test(trimmed)) return setFieldError(t('settings.usernameInvalidChars'))
    setSaving(true)
    setSaveError(null)
    try {
      await authApi.changeUsername(trimmed)
      setUsername(trimmed)
      toast.success(t('settings.usernameChanged'))
      onClose()
    } catch (err: unknown) {
      // Taken is the field's fault, said under it; anything else is the save's.
      if (getErrorStatus(err) === 409) setFieldError(t('settings.usernameTaken'))
      else setSaveError(t('common.error'))
    } finally {
      setSaving(false)
    }
  }

  return (
    <DialogForm
      title={t('settings.usernameEditTitle')}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('common.save')}
      submitting={saving}
      error={saveError}
    >
      <TextInput
        label={t('settings.username')}
        description={t('settings.usernameHint')}
        value={value}
        onChange={(next) => {
          setValue(next)
          setFieldError(null)
        }}
        autoComplete="username"
        hasSpellCheck={false}
        status={fieldError ? { type: 'error', message: fieldError } : undefined}
      />
    </DialogForm>
  )
}
