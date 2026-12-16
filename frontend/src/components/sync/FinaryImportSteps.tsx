import { useRef, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Field } from '@astryxdesign/core/Field'
import { Icon } from '@astryxdesign/core/Icon'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Selector } from '@astryxdesign/core/Selector'
import { Step, Stepper } from '@astryxdesign/core/Stepper'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { ArrowLeft, Eye, EyeSlash, UploadSimple } from '@phosphor-icons/react'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ColorPicker } from '@/components/shared/ColorPicker'
import { useMoney } from '@/hooks/use-money'
import { ACCOUNT_TYPES, accountTypeLabelKey } from '@/lib/constants'
import { cn } from '@/lib/utils'
import { availableTargets } from '@/features/sync/finary-mappings'
import type { FinaryStep, NewAccountField } from '@/features/sync/use-finary-import'
import type {
  FinaryAccountMapping,
  FinaryImportResultResponse,
  FinaryMappingAction,
  FinaryPreviewResponse,
} from '@/types/api'
import { ConnectorField, ConnectorSubmit } from './ConnectorControls'

/**
 * `page` is the Sync page, where the import sits in a card; `modal` is the add-account dialog.
 * The steps are the same: only the width of the main buttons differs, full in the dialog as
 * every other connector's.
 */
type FinaryVariant = 'page' | 'modal'

const ACTIONS: { value: FinaryMappingAction; labelKey: string }[] = [
  { value: 'SKIP', labelKey: 'sync.finary.skip' },
  { value: 'MAP_EXISTING', labelKey: 'sync.finary.mapExisting' },
  { value: 'CREATE_NEW', labelKey: 'sync.finary.createNew' },
]

export function FinaryStepIndicator({ step, variant }: { step: FinaryStep; variant: FinaryVariant }) {
  const { t } = useTranslation()
  return (
    // The dialog hides its own steps while Finary runs, so there is one row of steps, not two.
    <Stepper
      activeStep={step - 1}
      label={t('sync.finary.stepsLabel')}
      density={variant === 'modal' ? 'compact' : undefined}
      className="shrink-0 gap-2"
    >
      <Step step={0} label={t('sync.finary.step1')} />
      <Step step={1} label={t('sync.finary.step2')} />
      <Step step={2} label={t('sync.finary.step3')} />
    </Stepper>
  )
}

/** Signing in to Finary. It keeps what is typed itself: once signed in, it leaves the screen. */
export function FinaryLoginForm({ busy, onLogin, autoFocus = false }: {
  busy: boolean
  onLogin: (credentials: { email: string; password: string }) => void
  /** In the add-account dialog, opened to sign in; not on the page, as the other connectors. */
  autoFocus?: boolean
}) {
  const { t } = useTranslation()
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [showPassword, setShowPassword] = useState(false)

  function submit(event: FormEvent) {
    event.preventDefault()
    if (!email || !password) return
    onLogin({ email, password })
  }

  return (
    <form onSubmit={submit} className="flex flex-col gap-4">
      <ConnectorField
        id="finary-email"
        kind="email"
        label={t('sync.finary.email')}
        placeholder={t('sync.finary.emailPlaceholder')}
        value={email}
        onChange={setEmail}
        autoFocus={autoFocus}
      />
      {/* The eye beside the field rather than inside it: Astryx's field has no slot for it, and
          an input group would read the label twice. */}
      <div className="flex items-end gap-2">
        <div className="min-w-0 flex-1">
          <ConnectorField
            id="finary-password"
            kind="password"
            label={t('sync.finary.password')}
            value={password}
            onChange={setPassword}
            revealed={showPassword}
          />
        </div>
        <Button
          type="button"
          label={t(showPassword ? 'auth.hidePassword' : 'auth.showPassword')}
          icon={<Icon icon={showPassword ? EyeSlash : Eye} />}
          isIconOnly
          variant="secondary"
          onClick={() => setShowPassword((shown) => !shown)}
        />
      </div>
      <ConnectorSubmit
        busy={busy}
        disabled={!email || !password}
        label={t('sync.finary.login')}
        layout="full"
      />
    </form>
  )
}

/** The six-digit code Finary asks for when the account has two-step verification. */
export function FinaryTotpForm({ code, busy, onCodeChange, onSubmit, autoFocus = false }: {
  code: string
  busy: boolean
  onCodeChange: (code: string) => void
  onSubmit: () => void
  /** Only when the field comes up after a click: on a page that opens asking for a code, a
      focused field would pull the phone keyboard over the page before it is read. */
  autoFocus?: boolean
}) {
  const { t } = useTranslation()
  return (
    <form
      className="flex items-end gap-2"
      onSubmit={(event) => {
        event.preventDefault()
        if (code.length === 6) onSubmit()
      }}
    >
      <div className="min-w-0 flex-1">
        <ConnectorField
          id="finary-totp"
          kind="otp"
          label={t('sync.finary.totp')}
          hint={t('sync.finary.totpHint')}
          minLength={6}
          maxLength={6}
          value={code}
          onChange={onCodeChange}
          autoFocus={autoFocus}
        />
      </div>
      <Button
        type="submit"
        label={t('sync.finary.verify')}
        variant="primary"
        isLoading={busy}
        isDisabled={code.length !== 6}
      />
    </form>
  )
}

/** The divider and the .xlsx drop zone under the sign-in, the other way in. */
export function FinaryUploadZone({
  onFile,
  disabled,
}: {
  onFile: (file: File) => void
  disabled: boolean
}) {
  const { t } = useTranslation()
  const fileInputRef = useRef<HTMLInputElement>(null)
  const [dragOver, setDragOver] = useState(false)

  function onFileSelected(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0]
    if (file) onFile(file)
    if (fileInputRef.current) fileInputRef.current.value = ''
  }

  function onDrop(e: React.DragEvent) {
    e.preventDefault()
    setDragOver(false)
    const file = e.dataTransfer.files?.[0]
    if (file) onFile(file)
  }

  return (
    <>
      <div className="flex items-center gap-3" aria-hidden>
        <div className="h-px flex-1 bg-border" />
        <Text type="supporting" color="secondary">{t('sync.finary.or')}</Text>
        <div className="h-px flex-1 bg-border" />
      </div>

      <div
        className={cn(
          'flex flex-col items-center justify-center gap-3 rounded-xl border-2 border-dashed p-6 text-center transition-colors',
          dragOver ? 'border-primary bg-primary/5' : 'border-muted-foreground/25',
        )}
        onDragOver={(e) => { e.preventDefault(); setDragOver(true) }}
        onDragLeave={() => setDragOver(false)}
        onDrop={onDrop}
      >
        <span className="flex text-muted-foreground"><Icon icon={UploadSimple} size="md" /></span>
        <div className="flex flex-col gap-1">
          <Text weight="medium">{t('sync.finary.uploadFile')}</Text>
          <Text type="supporting" color="secondary">{t('sync.finary.uploadHint')}</Text>
        </div>
        {/* The zone takes a dropped file; on a phone, where nothing is dragged, the button is the way. */}
        <Button
          label={t('sync.finary.chooseFile')}
          icon={<Icon icon={UploadSimple} />}
          variant="secondary"
          isDisabled={disabled}
          onClick={() => fileInputRef.current?.click()}
        />
        <input ref={fileInputRef} type="file" accept=".xlsx" className="hidden" onChange={onFileSelected} />
      </div>
    </>
  )
}

interface FinaryMappingStepProps {
  preview: FinaryPreviewResponse
  mappings: FinaryAccountMapping[]
  loading: boolean
  hasSkipAll: boolean
  /** A row matched to no account, or a new account with no name: Import waits for it. */
  hasIncomplete: boolean
  onBack: () => void
  onImport: () => void
  onActionChange: (index: number, action: FinaryMappingAction) => void
  onTargetChange: (index: number, id: number) => void
  onNewAccountField: (index: number, field: NewAccountField, value: string) => void
  variant: FinaryVariant
}

export function FinaryMappingStep({
  preview,
  mappings,
  loading,
  hasSkipAll,
  hasIncomplete,
  onBack,
  onImport,
  onActionChange,
  onTargetChange,
  onNewAccountField,
  variant,
}: FinaryMappingStepProps) {
  const { t } = useTranslation()
  const money = useMoney()

  return (
    <div className="flex flex-col gap-4">
      <Text color="secondary">{t('sync.finary.mappingIntro')}</Text>

      <ul className="flex flex-col divide-y divide-border">
        {preview.accounts.map((account, index) => {
          const mapping = mappings[index]
          const actionId = `finary-action-${index}`
          return (
            <li key={account.finaryCategory + account.finaryId} className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0">
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  {/* Two lines before the cut: the name is what tells the rows apart. */}
                  <Text weight="medium" display="block" maxLines={2}>{account.finaryName}</Text>
                  {/* Picsou's name for the kind of account, not Finary's internal category. */}
                  <Text type="supporting" color="secondary" display="block">
                    {[account.finaryInstitution, t(accountTypeLabelKey(account.suggestedType)),
                      t('sync.finary.operations', { count: account.transactionCount })].filter(Boolean).join(' · ')}
                  </Text>
                </div>
                <Text weight="semibold" hasTabularNumbers className="shrink-0">
                  <CurrencyDisplay value={account.currentBalance} currency={account.nativeCurrency} />
                </Text>
              </div>

              <Field
                label={t('sync.finary.actionLabel', { name: account.finaryName })}
                isLabelHidden
                inputID={actionId}
                labelID={`${actionId}-label`}
                isGroupLabel
              >
                <SegmentedControl
                  id={actionId}
                  label={t('sync.finary.actionLabel', { name: account.finaryName })}
                  value={mapping?.action ?? 'SKIP'}
                  onChange={(value) => onActionChange(index, value as FinaryMappingAction)}
                  layout="fill"
                >
                  {ACTIONS.map(({ value, labelKey }) => (
                    <SegmentedControlItem key={value} value={value} label={t(labelKey)} />
                  ))}
                </SegmentedControl>
              </Field>

              {mapping?.action === 'MAP_EXISTING' && (
                <Selector
                  id={`finary-target-${index}`}
                  label={t('sync.finary.target')}
                  placeholder={t('sync.finary.targetPlaceholder')}
                  options={availableTargets(preview.existingPicsouAccounts, mappings, index).map((acc) => ({
                    value: String(acc.id),
                    label: acc.name,
                    // On a line of its own: the kind and the balance tell apart two accounts of the
                    // same name, and a phone would cut them off at the end of one long line.
                    description: `${t(accountTypeLabelKey(acc.type))} · ${money.amount(acc.currentBalance, acc.currency || undefined)}`,
                  }))}
                  value={mapping.targetAccountId != null ? String(mapping.targetAccountId) : undefined}
                  onChange={(value) => onTargetChange(index, Number(value))}
                  presentation="adaptive"
                  width="100%"
                />
              )}

              {mapping?.action === 'CREATE_NEW' && mapping.newAccount && (
                <div className="grid gap-3 sm:grid-cols-2">
                  <TextInput
                    id={`finary-new-name-${index}`}
                    label={t('accounts.accountName')}
                    value={mapping.newAccount.name}
                    onChange={(value) => onNewAccountField(index, 'name', value)}
                    placeholder={account.finaryName}
                  />
                  <Selector
                    id={`finary-new-type-${index}`}
                    label={t('accounts.accountType')}
                    options={ACCOUNT_TYPES.map((type) => ({ value: type.value, label: t(type.labelKey) }))}
                    value={mapping.newAccount.type}
                    onChange={(value) => onNewAccountField(index, 'type', value)}
                    presentation="adaptive"
                    width="100%"
                  />
                  <TextInput
                    id={`finary-new-provider-${index}`}
                    label={t('accounts.provider')}
                    isOptional
                    value={mapping.newAccount.provider ?? ''}
                    onChange={(value) => onNewAccountField(index, 'provider', value)}
                  />
                  <TextInput
                    {...({ maxLength: 3 } as Record<string, unknown>)}
                    id={`finary-new-currency-${index}`}
                    label={t('common.currency')}
                    autoCapitalize="characters"
                    value={mapping.newAccount.currency}
                    onChange={(value) => onNewAccountField(index, 'currency', value.toUpperCase())}
                  />
                  <div className="flex flex-col gap-2 sm:col-span-2">
                    <span id={`finary-new-color-${index}`}>
                      {/* The label type of the fields beside it, so the four read as one form. */}
                      <Text type="label">{t('sync.finary.newAccountColor')}</Text>
                    </span>
                    <div role="group" aria-labelledby={`finary-new-color-${index}`}>
                      <ColorPicker
                        value={mapping.newAccount.color ?? ''}
                        onChange={(color) => onNewAccountField(index, 'color', color)}
                      />
                    </div>
                  </div>
                </div>
              )}
            </li>
          )
        })}
      </ul>

      {/* Why Import is off, said where the member looks for the button. */}
      {(hasSkipAll || hasIncomplete) && (
        <Text type="supporting" color="secondary">
          {t(hasSkipAll ? 'sync.finary.nothingToImport' : 'sync.finary.incomplete')}
        </Text>
      )}

      {/* After the list, where the review ends. */}
      <div className={cn('flex gap-2', variant === 'modal' ? 'flex-col-reverse' : 'justify-between')}>
        <Button
          label={t('sync.finary.back')}
          icon={<Icon icon={ArrowLeft} />}
          variant="secondary"
          width={variant === 'modal' ? '100%' : undefined}
          isDisabled={loading}
          onClick={onBack}
        />
        <Button
          label={t('sync.finary.import')}
          variant="primary"
          width={variant === 'modal' ? '100%' : undefined}
          isLoading={loading}
          isDisabled={hasSkipAll || hasIncomplete}
          onClick={onImport}
        />
      </div>
    </div>
  )
}

export function FinaryResultStep({
  result,
  onDone,
  variant,
}: {
  result: FinaryImportResultResponse
  onDone: () => void
  variant: FinaryVariant
}) {
  const { t } = useTranslation()
  const stats = [
    { label: t('sync.finary.accountsCreated'), value: result.accountsCreated },
    { label: t('sync.finary.accountsMapped'), value: result.accountsMapped },
    { label: t('sync.finary.accountsSkipped'), value: result.accountsSkipped },
    { label: t('sync.finary.transactionsImported'), value: result.transactionsImported },
  ]

  return (
    <div className="flex flex-col gap-5">
      {/* Counts, not money: one ink for all four, the labels say which is which. Rows rather
          than tiles, so a label that wraps on a phone never pushes its number out of line. */}
      <dl className="flex flex-col divide-y divide-border">
        {stats.map(({ label, value }) => (
          <div key={label} className="flex items-baseline justify-between gap-3 py-2 first:pt-0">
            <dt><Text color="secondary">{label}</Text></dt>
            <dd><Text weight="semibold" hasTabularNumbers>{value}</Text></dd>
          </div>
        ))}
      </dl>

      {result.importedAccounts.length > 0 && (
        <div className="flex flex-col gap-2">
          <Text weight="medium">{t('sync.finary.importedTitle')}</Text>
          <ul className="flex flex-col divide-y divide-border">
            {result.importedAccounts.map((account) => (
              <li key={account.id} className="flex items-center gap-3 py-2">
                <span aria-hidden className="size-3 shrink-0 rounded-full" style={{ backgroundColor: account.color }} />
                <div className="min-w-0 flex-1">
                  <Text weight="medium" display="block" maxLines={2}>{account.name}</Text>
                  <Text type="supporting" color="secondary" display="block">{t(accountTypeLabelKey(account.type))}</Text>
                </div>
                <Text hasTabularNumbers className="shrink-0"><CurrencyDisplay value={account.currentBalance} /></Text>
              </li>
            ))}
          </ul>
        </div>
      )}

      <div>
        <Button
          label={t('sync.finary.done')}
          variant="primary"
          width={variant === 'modal' ? '100%' : undefined}
          onClick={onDone}
        />
      </div>
    </div>
  )
}
