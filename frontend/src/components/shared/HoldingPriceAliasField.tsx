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
  const { data } = usePriceAlias(accountId, ticker, open)
  const save = useSetPriceAlias()
  const current = data?.target ?? ''
  const [draft, setDraft] = useState<string | null>(null)
  const value = draft ?? current
  const dirty = value.trim().toUpperCase() !== current

  const submit = (target: string | null) => {
    save.mutate(
      { accountId, ticker, target },
      { onSuccess: () => setDraft(null) },
    )
  }

  return (
    <form
      className="space-y-2"
      onSubmit={(event) => {
        event.preventDefault()
        submit(value.trim() || null)
      }}
    >
      <Label htmlFor={inputId}>{t('holdings.priceAlias.label')}</Label>
      <div className="flex gap-2">
        <Input
          id={inputId}
          value={value}
          onChange={(event) => setDraft(event.target.value)}
          placeholder={t('holdings.priceAlias.placeholder')}
          aria-describedby={helpId}
          aria-invalid={save.isError || undefined}
          autoComplete="off"
          spellCheck={false}
        />
        <Button type="submit" variant="outline" disabled={!dirty || save.isPending}>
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
      <p id={helpId} className="text-xs text-muted-foreground">
        {save.isError ? t('holdings.priceAlias.error') : t('holdings.priceAlias.help')}
      </p>
    </form>
  )
}
