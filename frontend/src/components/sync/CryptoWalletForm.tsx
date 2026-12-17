import { useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Field } from '@astryxdesign/core/Field'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import type { ChainType } from '@/types/api'
import { SUPPORTED_CHAINS } from '@/types/api'
import { useAddCryptoWallet } from '@/features/sync/hooks'
import { useNativeFieldError } from '@/hooks/use-native-field-error'
import { CHAIN_NAMES } from '@/features/sync/crypto-names'
import { formatApiError } from '@/lib/errors'
import { ConnectorErrorCard } from './ConnectorDiagnostic'

interface CryptoWalletFormProps {
  onSuccess: () => void
  /** Cancel beside Track; only the `page` variant renders it. */
  onCancel?: () => void
  /** `page`: Track and Cancel side by side, in the Sync tab's card. `modal`: Track alone, across the add-account window. */
  variant: 'page' | 'modal'
}

// Astryx's field names no native constraint but hands its other props to the <input>: the
// browser still refuses to submit the form with the field empty, and no marker is drawn,
// since only an optional field says so.
const REQUIRED: Record<string, unknown> = { required: true }

export function CryptoWalletForm({ onSuccess, onCancel, variant }: CryptoWalletFormProps) {
  const { t } = useTranslation()
  const modal = variant === 'modal'
  const [chain, setChain] = useState<ChainType>('EVM')
  const [address, setAddress] = useState('')
  const [label, setLabel] = useState('')
  const [error, setError] = useState<string | null>(null)
  // An empty address is said under the field when Track is pressed, not in the browser's bubble.
  const addressCheck = useNativeFieldError(() => t('sync.field.missing'))

  const addMutation = useAddCryptoWallet()

  function handleSubmit(e: FormEvent) {
    e.preventDefault()
    setError(null)
    addMutation.mutate(
      { chain, address: address.trim(), label: label.trim() || undefined },
      {
        onSuccess,
        onError: (err: unknown) => setError(formatApiError(err, t, 'sync.wallets.connectError')),
      },
    )
  }

  const track = (
    <Button
      type="submit"
      label={t('sync.wallets.track')}
      variant="primary"
      isLoading={addMutation.isPending}
      width={modal ? '100%' : undefined}
    />
  )

  return (
    <form onSubmit={handleSubmit} className="flex flex-col gap-4">
      {error && <ConnectorErrorCard message={error} />}

      <div className="flex flex-col gap-1.5">
        <Field label={t('sync.wallets.chain')} inputID="wallet-chain" labelID="wallet-chain-label" isGroupLabel>
          <SegmentedControl
            id="wallet-chain"
            label={t('sync.wallets.chain')}
            value={chain}
            onChange={(value) => setChain(value as ChainType)}
            layout="fill"
          >
            {SUPPORTED_CHAINS.map((value) => (
              <SegmentedControlItem key={value} value={value} label={CHAIN_NAMES[value]} />
            ))}
          </SegmentedControl>
        </Field>
        {/* Under the choice rather than in the field's description: above it, the hint coming and
            going would move the segments under the pointer. */}
        {chain === 'EVM' && (
          <Text type="supporting" color="secondary">{t('sync.wallets.evmHint')}</Text>
        )}
      </div>

      <TextInput
        {...REQUIRED}
        {...addressCheck.fieldProps}
        id="wallet-address"
        label={t('sync.wallets.address')}
        status={addressCheck.message ? { type: 'error', message: addressCheck.message } : undefined}
        value={address}
        onChange={(value) => {
          addressCheck.clear()
          setAddress(value)
        }}
        autoComplete="off"
        autoCapitalize="none"
        hasSpellCheck={false}
      />

      <TextInput
        id="wallet-label"
        label={t('sync.wallets.label')}
        isOptional
        value={label}
        onChange={setLabel}
        autoComplete="off"
      />

      {modal ? track : (
        <div className="flex flex-wrap gap-2">
          {track}
          <Button type="button" label={t('common.cancel')} variant="secondary" onClick={onCancel} />
        </div>
      )}
    </form>
  )
}
