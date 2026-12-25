import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Dialog } from '@astryxdesign/core/Dialog'
import { FieldStatus } from '@astryxdesign/core/FieldStatus'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { Selector } from '@astryxdesign/core/Selector'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { Key, Plus, Prohibit, Trash } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { CopyValue } from '@/components/shared/CopyValue'
import { DialogActions, DialogForm, DialogLayout } from '@/components/shared/DialogForm'
import {
  useAccessKeys,
  useCreateAccessKey,
  useDeleteRevokedAccessKey,
  useRevokeAccessKey,
} from '@/features/accessKeys/hooks'
import { READ_SCOPES, WRITE_SCOPES, scopeI18nKey } from '@/features/accessKeys/scopes'
import { keyStatus, type KeyStatus } from '@/features/accessKeys/status'
import { isPlainHttpRemote } from '@/features/accessKeys/transport'
import type { AccessKey, AccessKeyCreated } from '@/features/accessKeys/api'
import { formatApiError } from '@/lib/errors'
import { formatDate, formatSince } from '@/lib/utils'
import { useAppStore } from '@/stores/app-store'
import { ActionRow } from '../security/ActionRow'
import { McpQuickConnect } from './McpQuickConnect'
import { scopeSummary } from './scope-summary'

// Only a usable key is green: an expired or revoked one is a past state, not a failure to flag.
const STATUS_BADGE: Record<KeyStatus, { variant: 'success' | 'neutral'; key: string }> = {
  active: { variant: 'success', key: 'statusActive' },
  expired: { variant: 'neutral', key: 'statusExpired' },
  revoked: { variant: 'neutral', key: 'statusRevoked' },
}

const EXPIRY_PRESET_DAYS = [7, 30, 60, 90] as const
type ExpiryPreset = `${(typeof EXPIRY_PRESET_DAYS)[number]}` | 'never'
const DEFAULT_EXPIRY_PRESET: ExpiryPreset = '90'
const MS_PER_DAY = 24 * 60 * 60 * 1000

function resolveExpiryIso(preset: ExpiryPreset, nowMs = Date.now()): string | null {
  if (preset === 'never') return null
  return new Date(nowMs + Number(preset) * MS_PER_DAY).toISOString()
}

/**
 * Applications' keys: the list with a way to revoke each, then to delete it once revoked, the
 * dialog that creates one and shows its secret once, and the card that connects an assistant to
 * Picsou with it.
 */
export function AccessKeysSection() {
  const { t } = useTranslation()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const desktopLockEnabled = useAppStore((s) => s.desktopLockEnabled)
  const { data: keys, isLoading } = useAccessKeys()
  const revokeKey = useRevokeAccessKey()
  const deleteKey = useDeleteRevokedAccessKey()

  const [createOpen, setCreateOpen] = useState(false)
  const [created, setCreated] = useState<AccessKeyCreated | null>(null)
  const [revokingId, setRevokingId] = useState<number | null>(null)
  const [deletingId, setDeletingId] = useState<number | null>(null)

  const endpoint = `${window.location.origin}/mcp`

  function handleRevoke() {
    if (revokingId == null) return
    revokeKey.mutate(revokingId, { onSuccess: () => setRevokingId(null) })
  }

  function handleDelete() {
    if (deletingId == null) return
    deleteKey.mutate(deletingId, { onSuccess: () => setDeletingId(null) })
  }

  return (
    <>
      <Card padding={5}>
        <CardHeader
          title={t('accessKeys.sectionTitle')}
          help={t('accessKeys.sectionDescription')}
          actions={
            <Button
              label={t('accessKeys.newKey')}
              icon={<Icon icon={Plus} />}
              variant="primary"
              size="sm"
              onClick={() => setCreateOpen(true)}
              className="picsou-touch-hit"
            />
          }
        />
        {isLoading ? (
          <Skeleton height={64} />
        ) : !Array.isArray(keys) || keys.length === 0 ? (
          <Text type="supporting" color="secondary">{t('accessKeys.empty')}</Text>
        ) : (
          <div className="@container divide-y divide-border">
            {keys.map((k) => (
              <KeyRow
                key={k.id}
                accessKey={k}
                onRevoke={() => setRevokingId(k.id)}
                onDelete={() => setDeletingId(k.id)}
              />
            ))}
          </div>
        )}
      </Card>

      <Card padding={5}>
        <CardHeader title={t('accessKeys.connectTitle')} help={t('accessKeys.connectIntro')} />
        <div className="flex min-w-0 flex-col gap-5">
          {desktopMode && !desktopLockEnabled && (
            <Banner
              status="info"
              title={t('desktop.oauthLogin.apiTabNote')}
              description={t('desktop.oauthLogin.apiTabNoteDetail')}
              role="note"
            />
          )}
          {isPlainHttpRemote(window.location) && (
            <Banner
              status="warning"
              title={t('accessKeys.connectHttpsWarning')}
              description={t('accessKeys.connectHttpsWarningDetail')}
              role="note"
            />
          )}
          <McpQuickConnect endpoint={endpoint} />
          <div className="flex min-w-0 flex-col gap-1.5">
            <Text type="label" color="secondary">{t('accessKeys.connectEndpointLabel')}</Text>
            <CopyValue value={endpoint} copyLabel={t('accessKeys.copyEndpoint')} />
          </div>
        </div>
      </Card>

      <Dialog
        isOpen={createOpen}
        onOpenChange={(open) => { if (!open) setCreateOpen(false) }}
        width={600}
        padding={6}
        purpose="form"
      >
        {/* Mounted only while open: each opening starts from an empty form. */}
        {createOpen && (
          <CreateKeyForm
            onClose={() => setCreateOpen(false)}
            onCreated={(result) => {
              setCreateOpen(false)
              setCreated(result)
            }}
          />
        )}
      </Dialog>

      {/* `required`: the secret is shown once, so neither Escape nor a click beside the dialog may
          throw it away; only "Done" closes it, and the secret leaves the page with it. */}
      <Dialog isOpen={created !== null} onOpenChange={() => {}} width={600} padding={6} purpose="required">
        {created && <SecretView secret={created.secret} endpoint={endpoint} onDone={() => setCreated(null)} />}
      </Dialog>

      <ConfirmDialog
        open={revokingId !== null}
        onOpenChange={(o) => { if (!o) { setRevokingId(null); revokeKey.reset() } }}
        title={t('accessKeys.revokeTitle')}
        description={t('accessKeys.revokeDescription')}
        confirmLabel={t('accessKeys.revoke')}
        onConfirm={handleRevoke}
        loading={revokeKey.isPending}
        error={revokeKey.isError ? formatApiError(revokeKey.error, t) : undefined}
        variant="destructive"
      />

      <ConfirmDialog
        open={deletingId !== null}
        onOpenChange={(o) => { if (!o) { setDeletingId(null); deleteKey.reset() } }}
        title={t('accessKeys.deleteTitle')}
        description={t('accessKeys.deleteDescription')}
        confirmLabel={t('common.delete')}
        onConfirm={handleDelete}
        loading={deleteKey.isPending}
        error={deleteKey.isError ? formatApiError(deleteKey.error, t) : undefined}
        variant="destructive"
      />
    </>
  )
}

function KeyRow({
  accessKey,
  onRevoke,
  onDelete,
}: {
  accessKey: AccessKey
  onRevoke: () => void
  onDelete: () => void
}) {
  const { t } = useTranslation()
  const status = keyStatus(accessKey)
  const badge = STATUS_BADGE[status]
  const use = accessKey.lastUsedAt
    ? t('accessKeys.lastUsed', { value: formatSince(accessKey.lastUsedAt, t) })
    : t('accessKeys.lastUsedNever')
  // The date that matters for the key's state: when it stopped working, or when it will. A key
  // without an end says nothing: no date already says it never expires.
  const expiry =
    status === 'revoked' && accessKey.revokedAt
      ? t('accessKeys.revokedOn', { value: formatDate(accessKey.revokedAt) })
      : status === 'expired' && accessKey.expiresAt
        ? t('accessKeys.expiredOn', { value: formatDate(accessKey.expiresAt) })
        : accessKey.expiresAt
          ? t('accessKeys.expires', { value: formatDate(accessKey.expiresAt) })
          : null

  return (
    <ActionRow
      icon={Key}
      label={
        <span className="flex flex-wrap items-center gap-2">
          <span className="break-words">{accessKey.name}</span>
          <Badge variant={badge.variant} label={t(`accessKeys.${badge.key}`)} />
        </span>
      }
      description={
        <>
          {scopeSummary(accessKey.scopes, t).map((line) => (
            <span key={line} className="block">{line}</span>
          ))}
          {/* One fact a line: joined by « · », the prefix, the last use and the date read as one
              run. The prefix tells two keys of the same name apart, as the client's settings show it. */}
          <span className="block">{use}</span>
          {expiry && <span className="block">{expiry}</span>}
          <span className="block font-mono">{accessKey.keyPrefix}…</span>
        </>
      }
    >
      {/* Deleting comes after revoking, never instead of it: a key in use is first cut off, and
          its row then says when, until the member no longer needs it. */}
      {status === 'revoked' ? (
        <Button
          label={t('common.delete')}
          icon={<Icon icon={Trash} />}
          variant="secondary"
          size="sm"
          aria-label={t('accessKeys.deleteNamed', { name: accessKey.name })}
          onClick={onDelete}
          className="picsou-touch-hit"
        />
      ) : (
        <Button
          label={t('accessKeys.revoke')}
          icon={<Icon icon={Prohibit} />}
          variant="secondary"
          size="sm"
          // Several rows carry the same button: its name says which key it revokes.
          aria-label={t('accessKeys.revokeNamed', { name: accessKey.name })}
          onClick={onRevoke}
          className="picsou-touch-hit"
        />
      )}
    </ActionRow>
  )
}

function CreateKeyForm({ onClose, onCreated }: { onClose: () => void; onCreated: (result: AccessKeyCreated) => void }) {
  const { t } = useTranslation()
  const createKey = useCreateAccessKey()
  const [name, setName] = useState('')
  const [selected, setSelected] = useState<string[]>([])
  const [expiry, setExpiry] = useState<ExpiryPreset>(DEFAULT_EXPIRY_PRESET)
  // Create stays pressable: a missing name or permission is said under its field once pressed,
  // and each message goes as soon as its field is filled.
  const [attempted, setAttempted] = useState(false)
  const nameMissing = name.trim() === ''
  const scopeMissing = selected.length === 0
  const hintId = useId()
  // The name first, as the old form did, but not on a phone: its keyboard would hide the form.
  const [coarsePointer] = useState(() => window.matchMedia('(pointer: coarse)').matches)

  function toggle(scope: string) {
    setSelected((prev) => (prev.includes(scope) ? prev.filter((s) => s !== scope) : [...prev, scope]))
  }

  // A partial group completes first, as a header checkbox does in any list; a full one empties.
  function toggleGroup(group: readonly string[]) {
    setSelected((prev) =>
      group.every((s) => prev.includes(s))
        ? prev.filter((s) => !group.includes(s))
        : Array.from(new Set([...prev, ...group])),
    )
  }

  function submit() {
    if (nameMissing || scopeMissing) {
      setAttempted(true)
      return
    }
    createKey.mutate(
      { name: name.trim(), scopes: selected, expiresAt: resolveExpiryIso(expiry) },
      { onSuccess: onCreated },
    )
  }

  return (
    <DialogForm
      title={t('accessKeys.createTitle')}
      subtitle={t('accessKeys.createDescription')}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('accessKeys.create')}
      submitting={createKey.isPending}
      error={createKey.isError ? formatApiError(createKey.error, t, 'accessKeys.error') : null}
    >
      {/* One under the other: the name's hint would push its box below the expiry's beside it. */}
      <TextInput
        label={t('accessKeys.nameLabel')}
        description={t('accessKeys.nameHint')}
        value={name}
        onChange={setName}
        width="100%"
        hasAutoFocus={!coarsePointer}
        status={attempted && nameMissing ? { type: 'error', message: t('accessKeys.nameRequired') } : undefined}
        {...({ maxLength: 100 } as Record<string, unknown>)}
      />
      <div className="sm:max-w-60">
        <Selector
          label={t('accessKeys.expiryLabel')}
          width="100%"
          presentation="adaptive"
          options={[
            ...EXPIRY_PRESET_DAYS.map((days) => ({ value: String(days), label: t('accessKeys.expiryDays', { count: days }) })),
            { value: 'never', label: t('accessKeys.expiryNever') },
          ]}
          value={expiry}
          onChange={(value) => { if (value) setExpiry(value as ExpiryPreset) }}
        />
      </div>

      <div role="group" aria-labelledby={`${hintId}-title`} aria-describedby={hintId} className="flex flex-col gap-4">
        <div className="flex flex-col gap-0.5">
          <Heading level={3} id={`${hintId}-title`}>{t('accessKeys.permissionsLabel')}</Heading>
          <Text id={hintId} type="supporting" color="secondary">{t('accessKeys.selectScopeHint')}</Text>
        </div>
        {attempted && scopeMissing && (
          <FieldStatus type="error" variant="detached" message={t('accessKeys.scopeRequired')} />
        )}
        <ScopeGroup
          label={t('accessKeys.groupRead')}
          scopes={READ_SCOPES}
          selected={selected}
          onToggle={toggle}
          onToggleAll={() => toggleGroup(READ_SCOPES)}
        />
        <ScopeGroup
          label={t('accessKeys.groupWrite')}
          scopes={WRITE_SCOPES}
          selected={selected}
          onToggle={toggle}
          onToggleAll={() => toggleGroup(WRITE_SCOPES)}
        />
      </div>
    </DialogForm>
  )
}

// Astryx centres a checkbox on its label and hint together; a hint over two or three lines would
// leave the box floating beside the middle of it, so it lines up with the label instead.
const CHECKBOX_ON_LABEL = '[&>div]:items-start'

/** A group's checkbox, ticked, empty or partly ticked, over its permissions, each with what it allows. */
function ScopeGroup({
  label,
  scopes,
  selected,
  onToggle,
  onToggleAll,
}: {
  label: string
  scopes: readonly string[]
  selected: string[]
  onToggle: (scope: string) => void
  onToggleAll: () => void
}) {
  const { t } = useTranslation()
  const count = scopes.filter((s) => selected.includes(s)).length
  const state = count === 0 ? false : count === scopes.length ? true : 'indeterminate'

  return (
    <section className="flex flex-col gap-2">
      <CheckboxInput
        label={label}
        description={t('accessKeys.groupCount', { count, total: scopes.length })}
        value={state}
        onChange={onToggleAll}
        className={CHECKBOX_ON_LABEL}
      />
      {/* Plain rows rather than a CheckboxList: its rows tint once ticked, and a whole group
          ticked at once would turn into one green block. The group's name tells a screen reader
          which "Accounts" it is in: reading and writing both have one. */}
      <ul role="group" aria-label={label} className="ml-7 grid grid-cols-1 gap-x-6 gap-y-3 sm:grid-cols-2">
        {scopes.map((scope) => {
          const k = scopeI18nKey(scope)
          return (
            <li key={scope} className="min-w-0">
              <CheckboxInput
                label={t(`accessKeys.scopes.${k}.label`)}
                description={t(`accessKeys.scopes.${k}.desc`)}
                value={selected.includes(scope)}
                onChange={() => onToggle(scope)}
                className={CHECKBOX_ON_LABEL}
              />
            </li>
          )
        })}
      </ul>
    </section>
  )
}

function SecretView({ secret, endpoint, onDone }: { secret: string; endpoint: string; onDone: () => void }) {
  const { t } = useTranslation()
  return (
    <DialogLayout
      title={t('accessKeys.secretTitle')}
      subtitle={t('accessKeys.secretWarning')}
      footer={
        <DialogActions>
          <Button label={t('accessKeys.done')} variant="primary" onClick={onDone} className="picsou-touch-hit" />
        </DialogActions>
      }
    >
      <CopyValue value={secret} copyLabel={t('accessKeys.copySecret')} />
      <section className="flex min-w-0 flex-col gap-3">
        <Heading level={3}>{t('accessKeys.connectQuickTitle')}</Heading>
        <McpQuickConnect endpoint={endpoint} token={secret} showTokenStatusHint />
      </section>
    </DialogLayout>
  )
}
