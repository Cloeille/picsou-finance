import { useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Eye, EyeSlash } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Selector } from '@astryxdesign/core/Selector'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ExchangeType } from '@/types/api'
import { SUPPORTED_EXCHANGES, exchangeRequiresApiPassphrase, exchangeRequiresApiSecret } from '@/types/api'
import { useAddCryptoExchange } from '@/features/sync/hooks'
import { useNativeFieldError } from '@/hooks/use-native-field-error'
import { EXCHANGE_NAMES } from '@/features/sync/crypto-names'
import { extractErrorMessage, formatApiError, getErrorCode, okxErrorKey } from '@/lib/errors'
import { EXCHANGE_API_KEY_MAX_LENGTH, EXCHANGE_API_PASSPHRASE_MAX_LENGTH, EXCHANGE_API_SECRET_MAX_LENGTH } from '@/lib/constants'
import { ConnectorErrorCard } from './ConnectorDiagnostic'

interface CryptoExchangeFormProps {
  onSuccess: () => void
  /** Cancel beside Connect; only the `page` variant renders it. */
  onCancel?: () => void
  /** `page`: Connect and Cancel side by side, in the Sync tab's card. `modal`: Connect alone, across the add-account window. */
  variant: 'page' | 'modal'
}

// Astryx's field names no native constraint but hands its other props to the <input>: the
// browser still refuses to submit the form with the field empty or over the length the backend
// takes, and no marker is drawn, since only an optional field says so. What it finds is said
// under the field (useNativeFieldError), not in its bubble.
function required(maxLength: number): Record<string, unknown> {
  return { required: true, maxLength }
}

/** An API credential: never offered for saving, never corrected, kept as typed. */
const CREDENTIAL_TRAITS = { autoComplete: 'off', autoCapitalize: 'none', hasSpellCheck: false } as const

export function CryptoExchangeForm({ onSuccess, onCancel, variant }: CryptoExchangeFormProps) {
  const { t } = useTranslation()
  const modal = variant === 'modal'
  const [exchangeType, setExchangeType] = useState<ExchangeType>('BINANCE')
  const [apiKey, setApiKey] = useState('')
  const [apiSecret, setApiSecret] = useState('')
  const [apiPassphrase, setApiPassphrase] = useState('')
  const [region, setRegion] = useState('')
  const [showSecret, setShowSecret] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // Connect is never greyed out: a press says under each field what is missing. The region list
  // is no native control, so its own check is set by the press itself.
  const [regionAttempted, setRegionAttempted] = useState(false)
  const missing = () => t('sync.field.missing')
  const apiKeyCheck = useNativeFieldError(missing)
  const secretCheck = useNativeFieldError(missing)
  const passphraseCheck = useNativeFieldError(missing)

  const addMutation = useAddCryptoExchange()
  const requiresSecret = exchangeRequiresApiSecret(exchangeType)
  const requiresPassphrase = exchangeRequiresApiPassphrase(exchangeType)
  const regions = SUPPORTED_EXCHANGES.find(exchange => exchange.type === exchangeType)?.regions ?? []
  const requiresRegion = regions.length > 0
  const needsRegion = requiresRegion && !regions.includes(region)

  function selectExchange(type: ExchangeType) {
    if (type === exchangeType) return
    setExchangeType(type)
    // Never submit credentials entered for one exchange to a different provider.
    setApiKey('')
    apiKeyCheck.clear()
    setApiSecret('')
    setApiPassphrase('')
    setRegion('')
    setRegionAttempted(false)
    secretCheck.clear()
    passphraseCheck.clear()
    setShowSecret(false)
    setError(null)
  }

  function handleSubmit(e: FormEvent) {
    e.preventDefault()
    // The region list is no native field: Enter in a text field would submit without one.
    if (needsRegion) return
    setError(null)
    addMutation.mutate(
      {
        type: exchangeType,
        apiKey,
        ...(requiresSecret && { apiSecret }),
        ...(requiresPassphrase && { apiPassphrase }),
        ...(requiresRegion && { region }),
      },
      {
        onSuccess,
        // Without this the backend's rejections (a wrong key, a missing or stray secret) leave
        // the form sitting there with no explanation at all.
        // The fallback names only the credentials this exchange actually takes: telling a Meria
        // user to check a secret they were never asked for sends them looking for a field that
        // does not exist.
        onError: (err: unknown) => {
          const key = okxErrorKey(getErrorCode(err))
          if (key) {
            setError(t(key))
            return
          }
          const fallbackKey = requiresPassphrase
            ? 'common.error'
            : requiresSecret ? 'sync.exchanges.connectError' : 'sync.exchanges.connectErrorKeyOnly'
          setError(modal ? formatApiError(err, t, fallbackKey) : extractErrorMessage(err) || t(fallbackKey))
        },
      },
    )
  }

  const connect = (
    <Button
      type="submit"
      label={t('sync.exchanges.connect')}
      variant="primary"
      isLoading={addMutation.isPending}
      onClick={() => setRegionAttempted(true)}
      width={modal ? '100%' : undefined}
    />
  )

  return (
    <form onSubmit={handleSubmit} className="flex flex-col gap-4">
      {error && <ConnectorErrorCard message={error} />}

      {/* A list rather than segments: the names do not fit side by side on a phone, and the
          list takes the next exchange without a redesign. */}
      <Selector
        id="exchange-type"
        label={t('sync.exchanges.type')}
        options={SUPPORTED_EXCHANGES.map(({ type }) => ({ value: type, label: EXCHANGE_NAMES[type] }))}
        value={exchangeType}
        onChange={(value) => selectExchange(value as ExchangeType)}
        presentation="adaptive"
        width="100%"
      />

      {requiresRegion && (
        <Selector
          id="exchange-region"
          label={t('sync.exchanges.region')}
          description={t(exchangeType === 'OKX' ? 'sync.exchanges.okxRegionHelp' : 'sync.exchanges.regionHelp')}
          placeholder={t('sync.exchanges.regionPlaceholder')}
          options={regions.map(code => ({
            value: code,
            label: t(`sync.exchanges.regions.${code}`, { defaultValue: code }),
          }))}
          value={region || undefined}
          onChange={setRegion}
          // No "required" marker, as on every other field here: a press of Connect without a
          // region says it under the list.
          status={regionAttempted && needsRegion ? { type: 'error', message: t('sync.field.chooseOne') } : undefined}
          presentation="adaptive"
          width="100%"
        />
      )}

      <TextInput
        {...CREDENTIAL_TRAITS}
        {...required(EXCHANGE_API_KEY_MAX_LENGTH)}
        {...apiKeyCheck.fieldProps}
        id="exchange-api-key"
        label={t('sync.exchanges.apiKey')}
        description={exchangeType === 'BITVAVO'
          ? t('sync.exchanges.bitvavoKeyHelp')
          : !requiresSecret && !requiresPassphrase ? t('sync.exchanges.apiKeyOnly') : undefined}
        status={apiKeyCheck.message ? { type: 'error', message: apiKeyCheck.message } : undefined}
        value={apiKey}
        onChange={(value) => {
          apiKeyCheck.clear()
          setApiKey(value)
        }}
      />

      {requiresSecret && (
        // The secret is long and pasted: the eye lets the member check what landed in the field.
        // Beside the field rather than in an InputGroup, whose label would be read twice.
        // Level with the field rather than its foot: a message under the field after a press would
        // otherwise carry the eye down with it. The label above is one 20 px line, then 4 px.
        <div className="flex items-start gap-2">
          <div className="min-w-0 flex-1">
            <TextInput
              {...CREDENTIAL_TRAITS}
              {...required(EXCHANGE_API_SECRET_MAX_LENGTH)}
              {...secretCheck.fieldProps}
              id="exchange-api-secret"
              type={showSecret ? 'text' : 'password'}
              label={t('sync.exchanges.apiSecret')}
              status={secretCheck.message ? { type: 'error', message: secretCheck.message } : undefined}
              value={apiSecret}
              onChange={(value) => {
                secretCheck.clear()
                setApiSecret(value)
              }}
            />
          </div>
          <Button
            type="button"
            label={t(showSecret ? 'sync.exchanges.hideSecret' : 'sync.exchanges.showSecret')}
            icon={<Icon icon={showSecret ? EyeSlash : Eye} />}
            isIconOnly
            variant="secondary"
            onClick={() => setShowSecret((shown) => !shown)}
            className="mt-6"
          />
        </div>
      )}

      {requiresPassphrase && (
        <TextInput
          {...CREDENTIAL_TRAITS}
          {...required(EXCHANGE_API_PASSPHRASE_MAX_LENGTH)}
          {...passphraseCheck.fieldProps}
          id="exchange-api-passphrase"
          type="password"
          label={t('sync.exchanges.apiPassphrase')}
          status={passphraseCheck.message ? { type: 'error', message: passphraseCheck.message } : undefined}
          value={apiPassphrase}
          onChange={(value) => {
            passphraseCheck.clear()
            setApiPassphrase(value)
          }}
        />
      )}

      {modal ? connect : (
        <div className="flex flex-wrap gap-2">
          {connect}
          <Button type="button" label={t('common.cancel')} variant="secondary" onClick={onCancel} />
        </div>
      )}
    </form>
  )
}
