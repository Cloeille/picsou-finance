import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { usePriceAlias, useSetPriceAlias } from '@/features/analysis/hooks'

interface HoldingPriceAliasFieldProps {
  accountId: number
  ticker: string
  open: boolean
}

/**
 * "Follows the price of": a line without a price of its own (a loyalty-bonus share line under its
 * own ISIN, an unquoted fund class) can follow a listed instrument one to one (#1034). Saving
 * rebuilds the account's history server-side.
 */
export function HoldingPriceAliasField({ accountId, ticker, open }: HoldingPriceAliasFieldProps) {
  const { t } = useTranslation()
  const { data, isError: loadFailed, refetch, isFetching } = usePriceAlias(accountId, ticker, open)
  const save = useSetPriceAlias()
  const current = data?.target ?? ''
  const editable = data?.editable ?? false
  const [draft, setDraft] = useState<string | null>(null)
  const value = draft ?? current
  const dirty = value.trim().toUpperCase() !== current

  if (loadFailed && !data) {
    return (
      <div className="flex flex-col items-start gap-3">
        <Banner status="error" title={t('holdings.priceAlias.loadError')} role="alert" />
        <Button
          label={t('holdings.priceAlias.retry')}
          variant="secondary"
          size="sm"
          isLoading={isFetching}
          onClick={() => void refetch()}
          className="picsou-touch-hit"
        />
      </div>
    )
  }

  const canSave = dirty && !save.isPending && data != null

  const submit = (target: string | null) => {
    save.mutate(
      { accountId, ticker, target },
      { onSuccess: () => setDraft(null) },
    )
  }

  // A co-owner sees which price the account follows (the owner's choice) but cannot change it.
  if (data && !editable) {
    return (
      <MetadataList columns={1} label={{ position: 'top' }}>
        <MetadataListItem label={t('holdings.priceAlias.label')}>{current || '\u2013'}</MetadataListItem>
      </MetadataList>
    )
  }

  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault()
        // Enter on an unchanged value would only replay the same save and rebuild.
        if (!canSave) return
        submit(value.trim() || null)
      }}
    >
      {/* The buttons level with the field rather than its foot: a failed save's message under the
          field would otherwise carry them down. The label above is one 20 px line, then 4 px. */}
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <TextInput
            label={t('holdings.priceAlias.label')}
            value={value}
            onChange={(next) => {
              setDraft(next)
              // A new value makes the last save's error stale.
              if (save.isError) save.reset()
            }}
            placeholder={t('holdings.priceAlias.placeholder')}
            autoComplete="off"
            hasSpellCheck={false}
            status={save.isError ? { type: 'error', message: t('holdings.priceAlias.error') } : undefined}
            // Typing during a save would be wiped when it completes.
            isDisabled={save.isPending || !data}
          />
        </div>
        <Button type="submit" label={t('holdings.priceAlias.save')} variant="secondary" isDisabled={!canSave} isLoading={save.isPending} className="picsou-touch-hit mt-6" />
        {current && (
          <Button
            label={t('holdings.priceAlias.clear')}
            variant="ghost"
            isDisabled={save.isPending}
            onClick={() => submit(null)}
            className="picsou-touch-hit mt-6"
          />
        )}
      </div>
      <Text type="supporting" color="secondary">{t('holdings.priceAlias.help')}</Text>
    </form>
  )
}
