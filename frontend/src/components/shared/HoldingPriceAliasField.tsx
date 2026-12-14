import { useState, useId } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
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
  const inputId = useId()
  const helpId = useId()
  const { data, isError: loadFailed, refetch, isFetching } = usePriceAlias(accountId, ticker, open)
  const save = useSetPriceAlias()
  const current = data?.target ?? ''
  const editable = data?.editable ?? false
  const [draft, setDraft] = useState<string | null>(null)
  const value = draft ?? current
  const dirty = value.trim().toUpperCase() !== current

  if (loadFailed && !data) {
    return (
      <div className="space-y-2">
        <p className="text-xs text-muted-foreground">{t('holdings.priceAlias.label')}</p>
        <p role="alert" className="text-sm text-destructive">{t('holdings.priceAlias.loadError')}</p>
        <Button type="button" variant="outline" size="sm" disabled={isFetching} onClick={() => void refetch()}>
          {t('holdings.priceAlias.retry')}
        </Button>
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
      <div className="space-y-1">
        <p className="text-xs text-muted-foreground">{t('holdings.priceAlias.label')}</p>
        <p className="text-sm font-semibold">{current || '\u2013'}</p>
      </div>
    )
  }

  return (
    <form
      className="space-y-2"
      onSubmit={(event) => {
        event.preventDefault()
        // Enter on an unchanged value would only replay the same save and rebuild.
        if (!canSave) return
        submit(value.trim() || null)
      }}
    >
      <Label htmlFor={inputId}>{t('holdings.priceAlias.label')}</Label>
      <div className="flex gap-2">
        <Input
          id={inputId}
          value={value}
          onChange={(event) => {
            setDraft(event.target.value)
            // A new value makes the last save's error stale.
            if (save.isError) save.reset()
          }}
          placeholder={t('holdings.priceAlias.placeholder')}
          aria-describedby={helpId}
          aria-invalid={save.isError || undefined}
          autoComplete="off"
          spellCheck={false}
          // Typing during a save would be wiped when it completes.
          disabled={save.isPending || !data}
        />
        <Button type="submit" variant="outline" disabled={!canSave}>
          {t('holdings.priceAlias.save')}
        </Button>
        {current && (
          <Button
            type="button"
            variant="ghost"
            disabled={save.isPending}
            onClick={() => submit(null)}
          >
            {t('holdings.priceAlias.clear')}
          </Button>
        )}
      </div>
      {save.isError ? (
        <p id={helpId} role="alert" className="text-xs text-destructive">
          {t('holdings.priceAlias.error')}
        </p>
      ) : (
        <p id={helpId} className="text-xs text-muted-foreground">
          {t('holdings.priceAlias.help')}
        </p>
      )}
    </form>
  )
}
