import { useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { formatApiError } from '@/lib/errors'
import { useConsentInfo } from '@/features/oauthConsent/hooks'
import { ALL_SCOPES, scopeGroup, scopeI18nKey } from '@/features/accessKeys/scopes'
import { PublicCard, PublicPage } from '@/components/shared/PublicPage'

// Astryx centres a checkbox on its label and hint together; a hint over two lines would leave the
// box floating beside the middle of it, so it lines up with the label instead.
const CHECKBOX_ON_LABEL = '[&>div]:items-start'

/** One requested permission: what it is called and what it allows, ticked until the member unticks it. */
function ScopeCheckbox({ scope, checked, onToggle }: { scope: string; checked: boolean; onToggle: () => void }) {
  const { t } = useTranslation()
  const k = scopeI18nKey(scope)
  // Picsou's own scopes share their words with access keys; the standard OpenID ones (openid,
  // profile) have their own; anything else shows its name rather than a raw translation key.
  const label = t(`accessKeys.scopes.${k}.label`, {
    defaultValue: t(`oauthConsent.standardScopes.${k}.label`, { defaultValue: scope }),
  })
  const desc = t(`accessKeys.scopes.${k}.desc`, {
    defaultValue: t(`oauthConsent.standardScopes.${k}.desc`, { defaultValue: '' }),
  })
  return (
    <CheckboxInput
      label={label}
      description={desc || undefined}
      value={checked}
      onChange={onToggle}
      className={CHECKBOX_ON_LABEL}
    />
  )
}

function ScopeGroup({
  id,
  label,
  scopes,
  selected,
  onToggle,
}: {
  id: string
  label: string
  scopes: string[]
  selected: string[]
  onToggle: (scope: string) => void
}) {
  if (scopes.length === 0) return null
  return (
    <section role="group" aria-labelledby={id} className="flex flex-col gap-3">
      <Text id={id} weight="medium">{label}</Text>
      <ul className="grid grid-cols-1 gap-x-6 gap-y-3 sm:grid-cols-2">
        {scopes.map((s) => (
          <li key={s} className="min-w-0">
            <ScopeCheckbox scope={s} checked={selected.includes(s)} onToggle={() => onToggle(s)} />
          </li>
        ))}
      </ul>
    </section>
  )
}

/**
 * The page an outside app (an AI assistant, a script) sends the member to before it may read or
 * change their Picsou data. Every requested permission starts ticked; the member unticks what they
 * will not share, then allows or refuses. The answer goes back as a plain form post to the
 * authorization server, which reads one `scope` field per permission granted.
 */
export function ConsentPage() {
  const { t } = useTranslation()
  const [searchParams] = useSearchParams()
  const clientId = searchParams.get('client_id') ?? ''
  const scopeParam = searchParams.get('scope') ?? ''
  const state = searchParams.get('state') ?? ''

  const { data, isLoading, isError, error } = useConsentInfo({ clientId, scope: scopeParam, state })

  // Every requested scope starts pre-approved (standard consent-screen UX) — the member opts OUT
  // of a scope by unticking it. Synced during render rather than in an effect: react-query keeps
  // `data` referentially stable until it refetches, so this re-syncs only on a new result.
  const [selectedScopes, setSelectedScopes] = useState<string[]>([])
  const [syncedData, setSyncedData] = useState(data)
  if (data && data !== syncedData) {
    setSyncedData(data)
    setSelectedScopes(data.requestedScopes)
  }
  // Set just before a refusal is posted: the form then carries no scope at all.
  const [denying, setDenying] = useState(false)

  const formRef = useRef<HTMLFormElement>(null)

  function toggleScope(scope: string) {
    setSelectedScopes((prev) => (prev.includes(scope) ? prev.filter((s) => s !== scope) : [...prev, scope]))
  }

  // Approve: post the form as it stands, one hidden `scope` field per ticked permission.
  function handleApprove() {
    formRef.current?.requestSubmit()
  }

  // Deny: post the same form with no `scope` field. The authorization server reads a consent
  // post that grants nothing as a refusal and answers `access_denied` to the app. flushSync
  // removes the fields from the DOM before the browser collects the form.
  function handleDeny() {
    flushSync(() => setDenying(true))
    formRef.current?.requestSubmit()
  }

  const requestedScopes = data?.requestedScopes ?? []
  // scopeGroup only knows Picsou's scopes and files anything else as a write. A standard scope
  // such as openid only asks who the member is, so it gets a group of its own.
  const picsouScopes = new Set<string>(ALL_SCOPES)
  const readScopes = requestedScopes.filter((s) => picsouScopes.has(s) && scopeGroup(s) === 'read')
  const writeScopes = requestedScopes.filter((s) => picsouScopes.has(s) && scopeGroup(s) === 'write')
  const otherScopes = requestedScopes.filter((s) => !picsouScopes.has(s))

  return (
    <PublicPage width={560}>
      <PublicCard
        title={data ? t('oauthConsent.title', { app: data.clientName }) : t('oauthConsent.titleGeneric')}
        subtitle={data && requestedScopes.length > 0 ? t('oauthConsent.description') : undefined}
      >
        {!clientId ? (
          <Banner role="alert" status="error" title={t('oauthConsent.missingParams')} />
        ) : isLoading ? (
          <div role="status" className="flex justify-center py-4">
            <Spinner size="md" label={t('oauthConsent.loading')} />
          </div>
        ) : isError ? (
          <Banner role="alert" status="error" title={formatApiError(error, t, 'oauthConsent.error')} />
        ) : (
          <form
            ref={formRef}
            method="post"
            action="/oauth2/authorize"
            noValidate
            data-testid="consent-form"
            className="flex flex-col gap-6"
          >
            <input type="hidden" name="client_id" value={clientId} />
            <input type="hidden" name="state" value={state} />
            {!denying && selectedScopes.map((s) => <input key={s} type="hidden" name="scope" value={s} />)}

            {requestedScopes.length === 0 ? (
              <Text color="secondary">{t('oauthConsent.noScopes')}</Text>
            ) : (
              <>
                <ScopeGroup
                  id="consent-group-other"
                  label={t('oauthConsent.groupOther')}
                  scopes={otherScopes}
                  selected={selectedScopes}
                  onToggle={toggleScope}
                />
                <ScopeGroup
                  id="consent-group-read"
                  label={t('accessKeys.groupRead')}
                  scopes={readScopes}
                  selected={selectedScopes}
                  onToggle={toggleScope}
                />
                <ScopeGroup
                  id="consent-group-write"
                  label={t('accessKeys.groupWrite')}
                  scopes={writeScopes}
                  selected={selectedScopes}
                  onToggle={toggleScope}
                />
              </>
            )}

            {/* Allow comes first on a phone, under the thumb; on a wider screen it closes the row. */}
            <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
              <Button label={t('oauthConsent.deny')} variant="secondary" onClick={handleDeny} />
              <Button label={t('oauthConsent.approve')} variant="primary" onClick={handleApprove} />
            </div>
          </form>
        )}
      </PublicCard>
    </PublicPage>
  )
}
