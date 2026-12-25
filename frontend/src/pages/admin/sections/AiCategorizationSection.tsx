import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Badge } from '@astryxdesign/core/Badge'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Collapsible } from '@astryxdesign/core/Collapsible'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Icon } from '@astryxdesign/core/Icon'
import { NumberInput } from '@astryxdesign/core/NumberInput'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { PencilSimple, Plus, Trash } from '@phosphor-icons/react'
import { CardHeader } from '@/components/shared/CardHeader'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { DialogForm } from '@/components/shared/DialogForm'
import type { AdminAiSettings, AiTestResult } from '@/features/admin/api'
import { useListAiModels, useTestAi, useUpdateAi } from '@/features/admin/hooks'
import { extractErrorMessage } from '@/lib/errors'
import { useAppStore } from '@/stores/app-store'

type ApiKeyRequirement = 'required' | 'optional' | 'none'

interface ProviderSpec {
  value: string
  label?: string
  labelKey?: string
  baseUrl: string
  desktopBaseUrl?: string
  model: string
  maxConcurrency: number
  apiKey: ApiKeyRequirement
}

const PROVIDERS: readonly ProviderSpec[] = [
  { value: 'anthropic', label: 'Anthropic', baseUrl: 'https://api.anthropic.com', model: 'claude-haiku-5-5', maxConcurrency: 8, apiKey: 'required' },
  { value: 'openai', label: 'OpenAI', baseUrl: 'https://api.openai.com', model: 'gpt-4o-mini', maxConcurrency: 8, apiKey: 'required' },
  { value: 'gemini', label: 'Google Gemini', baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai', model: 'gemini-flash-latest', maxConcurrency: 4, apiKey: 'required' },
  { value: 'mistral', label: 'Mistral', baseUrl: 'https://api.mistral.ai', model: 'mistral-small-latest', maxConcurrency: 4, apiKey: 'required' },
  { value: 'openrouter', label: 'OpenRouter', baseUrl: 'https://openrouter.ai/api', model: 'anthropic/claude-3.5-haiku', maxConcurrency: 8, apiKey: 'required' },
  // In Docker the model server is the `ollama` service; the desktop app reaches the one on the Mac.
  { value: 'ollama', label: 'Ollama', baseUrl: 'http://ollama:11434', desktopBaseUrl: 'http://localhost:11434', model: 'qwen3:0.6b', maxConcurrency: 4, apiKey: 'none' },
  { value: 'custom', labelKey: 'admin.ai.providerCustom', baseUrl: '', model: '', maxConcurrency: 4, apiKey: 'optional' },
]

const getProviderSpec = (value: string) => PROVIDERS.find((p) => p.value === value)

function defaultBaseUrlFor(spec: ProviderSpec | undefined, desktopMode: boolean): string {
  if (!spec) return ''
  return desktopMode && spec.desktopBaseUrl ? spec.desktopBaseUrl : spec.baseUrl
}

function urlOrigin(raw: string): string | null {
  try {
    const { origin } = new URL(raw.trim())
    return origin === 'null' ? null : origin
  } catch {
    return null
  }
}

interface FormValues {
  provider: string
  model: string
  baseUrl: string
  apiKey: string
  maxConcurrency: number
}

function formValuesFromSettings(settings: AdminAiSettings, desktopMode: boolean): FormValues {
  // With no service saved, the stored values are the server's blanks: the first service's own
  // defaults apply, its number of requests at once included.
  const saved = settings.provider !== 'none' ? settings : null
  const provider = saved?.provider ?? 'anthropic'
  const spec = getProviderSpec(provider)
  return {
    provider,
    model: saved?.model || spec?.model || '',
    baseUrl: saved?.baseUrl || defaultBaseUrlFor(spec, desktopMode),
    apiKey: '',
    maxConcurrency: saved?.maxConcurrency ?? spec?.maxConcurrency ?? 4,
  }
}

function useProviderLabel() {
  const { t } = useTranslation()
  return (value: string) => {
    const spec = getProviderSpec(value)
    if (!spec) return value
    return spec.labelKey ? t(spec.labelKey) : (spec.label ?? value)
  }
}

/** What a connection test said: the service's own words (often English) under our verdict. */
function TestOutcome({ data, error }: { data: AiTestResult | undefined; error: unknown }) {
  const { t } = useTranslation()
  // The server words its outcome in English. A success needs no more than the title; a failure
  // keeps the server's words, which carry the provider's own reason (a refused key, a wrong model).
  if (data?.ok) return <Banner status="success" title={t('admin.ai.testOk')} />
  if (data?.ok === false || error) {
    return (
      <Banner
        status="error"
        title={t('admin.ai.testFailed')}
        description={data?.message ?? extractErrorMessage(error)}
        role="alert"
      />
    )
  }
  return null
}

/**
 * Administration → AI and categorisation: the optional service that sorts what the rules leave
 * uncategorised. A summary of the saved service with its test, edit and removal, or a line saying
 * there is none; choosing or editing one happens in a dialog.
 */
export function AiCategorizationSection({ settings }: { settings: AdminAiSettings }) {
  const { t } = useTranslation()
  const providerLabel = useProviderLabel()
  const update = useUpdateAi()
  const testAi = useTestAi()
  const [formOpen, setFormOpen] = useState(false)
  const [confirmRemove, setConfirmRemove] = useState(false)

  const desktopMode = useAppStore((state) => state.desktopMode)
  const isConfigured = settings.provider !== 'none'
  const savedSpec = getProviderSpec(settings.provider)
  const displayedModel = settings.model || savedSpec?.model || ''
  // The form saves the service's own address too; only one the admin changed is worth a line.
  const customAddress =
    settings.baseUrl && settings.baseUrl !== defaultBaseUrlFor(savedSpec, desktopMode) ? settings.baseUrl : ''

  function openForm() {
    testAi.reset?.()
    setFormOpen(true)
  }

  async function removeProvider() {
    try {
      await update.mutateAsync({ provider: 'none', model: '', baseUrl: '', apiKey: '', maxConcurrency: 4 })
    } catch {
      // The confirmation stays open on the error it shows.
      return
    }
    testAi.reset?.()
    setConfirmRemove(false)
    toast.success(t('admin.ai.removed'))
  }

  return (
    <Card padding={5}>
      <CardHeader
        title={t('admin.ai.title')}
        help={t('admin.ai.description')}
        actions={
          !isConfigured && (
            <Button
              variant="primary"
              size="sm"
              icon={<Icon icon={Plus} />}
              className="picsou-touch-hit"
              label={t('admin.ai.addProvider')}
              onClick={openForm}
            />
          )
        }
      />

      {!isConfigured ? (
        <Text type="supporting" color="secondary">{t('admin.ai.empty')}</Text>
      ) : (
        <div className="flex flex-col gap-4">
          <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
            <div className="flex min-w-0 flex-col gap-1">
              <div className="flex flex-wrap items-center gap-2">
                <Text weight="medium">{providerLabel(settings.provider)}</Text>
                <Badge variant="success" label={t('admin.ai.statusActive')} />
              </div>
              {displayedModel && (
                <Text type="supporting" color="secondary" className="break-all">
                  {t('admin.ai.summaryModel', { model: displayedModel })}
                </Text>
              )}
              {customAddress && (
                <Text type="supporting" color="secondary" className="break-all">
                  {t('admin.ai.summaryAddress', { address: customAddress })}
                </Text>
              )}
            </div>
            <div className="flex shrink-0 flex-wrap items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                className="picsou-touch-hit"
                label={t('admin.ai.test')}
                isLoading={testAi.isPending}
                onClick={() =>
                  testAi.mutate({ provider: settings.provider, model: settings.model, baseUrl: settings.baseUrl, apiKey: '' })
                }
              />
              {/* Kept together so the bin never wraps onto a line of its own on a phone. */}
              <div className="flex items-center gap-2">
                <Button
                  variant="secondary"
                  size="sm"
                  icon={<Icon icon={PencilSimple} />}
                  className="picsou-touch-hit"
                  label={t('common.edit')}
                  onClick={openForm}
                />
                <Button
                  variant="ghost"
                  size="sm"
                  isIconOnly
                  icon={<Icon icon={Trash} />}
                  className="picsou-touch-hit"
                  label={t('admin.ai.removeProvider')}
                  onClick={() => setConfirmRemove(true)}
                />
              </div>
            </div>
          </div>
          <TestOutcome data={testAi.data} error={testAi.isError ? testAi.error : null} />
        </div>
      )}

      <Dialog isOpen={formOpen} onOpenChange={setFormOpen} width={560} padding={6} purpose="form">
        {formOpen && <ProviderForm settings={settings} onClose={() => setFormOpen(false)} />}
      </Dialog>

      <ConfirmDialog
        open={confirmRemove}
        onOpenChange={setConfirmRemove}
        title={t('admin.ai.removeProvider')}
        description={t('admin.ai.removeProviderConfirm')}
        confirmLabel={t('admin.ai.remove')}
        variant="destructive"
        error={update.error ? extractErrorMessage(update.error) : undefined}
        onConfirm={() => void removeProvider()}
        loading={update.isPending}
      />
    </Card>
  )
}

type FieldErrors = Partial<Record<'baseUrl' | 'model' | 'apiKey', string>>

/**
 * Choosing or editing the service. Mounted only while its dialog is open, so each opening starts
 * from the saved settings. The service's address and the number of requests at once are filled
 * for each service and sit behind "Advanced", except for another OpenAI-compatible service, whose
 * address only the member knows.
 */
function ProviderForm({ settings, onClose }: { settings: AdminAiSettings; onClose: () => void }) {
  const { t } = useTranslation()
  const providerLabel = useProviderLabel()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const update = useUpdateAi()
  const testAi = useTestAi()
  const listModels = useListAiModels()

  const isConfigured = settings.provider !== 'none'
  const [values, setValues] = useState<FormValues>(() => formValuesFromSettings(settings, desktopMode))
  const [errors, setErrors] = useState<FieldErrors>({})
  // The model list last asked for, so leaving a field twice does not ask the service twice.
  const lastModelsKey = useRef<string | null>(null)

  const spec = getProviderSpec(values.provider)
  // The saved key is kept only for the provider it was saved with.
  const keyKept = settings.apiKeyPresent && values.provider === settings.provider
  const modelSuggestions = listModels.data?.ok ? listModels.data.models : []
  const modelsFailed = listModels.isError || listModels.data?.ok === false

  function canFetchModelsFor(provider: string, baseUrl: string, apiKey: string): boolean {
    const target = getProviderSpec(provider)
    if (!target) return false
    if (target.apiKey === 'required') {
      // A saved key may be sent only back to the address it was saved for.
      const savedOrigin = urlOrigin(
        settings.baseUrl.trim() || defaultBaseUrlFor(getProviderSpec(settings.provider), desktopMode),
      )
      const kept =
        settings.apiKeyPresent &&
        provider === settings.provider &&
        savedOrigin !== null &&
        savedOrigin === urlOrigin(baseUrl.trim() || defaultBaseUrlFor(target, desktopMode))
      return Boolean(apiKey.trim() || kept)
    }
    if (provider === 'custom') return Boolean(baseUrl.trim())
    return true
  }

  function requestModelList(provider: string, baseUrl: string, apiKey: string, force = false) {
    if (!canFetchModelsFor(provider, baseUrl, apiKey)) return
    const payload = { provider, baseUrl: baseUrl.trim(), apiKey: provider === 'ollama' ? '' : apiKey }
    const requestKey = `${payload.provider}\0${payload.baseUrl}\0${payload.apiKey}`
    if (!force && lastModelsKey.current === requestKey && (listModels.isPending || listModels.data?.ok)) return
    lastModelsKey.current = requestKey
    listModels.mutate(payload)
  }

  // An edit lists the saved provider's models at once, with its kept key.
  const listSavedModels = useEffectEvent(() => {
    if (isConfigured) requestModelList(values.provider, values.baseUrl, '', true)
  })
  useEffect(() => listSavedModels(), [])

  function changeProvider(next: string) {
    const nextSpec = getProviderSpec(next)
    // A URL or a model typed for one provider is wrong for another: each provider starts from its
    // defaults, and the saved provider from its saved values.
    const saved = next === settings.provider ? settings : null
    const nextBaseUrl = saved?.baseUrl.trim() || defaultBaseUrlFor(nextSpec, desktopMode)
    setValues({
      provider: next,
      baseUrl: nextBaseUrl,
      model: saved?.model.trim() || nextSpec?.model || '',
      apiKey: '',
      maxConcurrency: saved?.maxConcurrency ?? nextSpec?.maxConcurrency ?? 4,
    })
    setErrors({})
    testAi.reset?.()
    listModels.reset?.()
    lastModelsKey.current = null
    if (next === 'ollama' || (settings.apiKeyPresent && next === settings.provider)) {
      requestModelList(next, nextBaseUrl, '', true)
    }
  }

  function setField<K extends keyof FormValues>(field: K, value: FormValues[K]) {
    setValues((prev) => ({ ...prev, [field]: value }))
    setErrors((prev) => (field in prev ? { ...prev, [field]: undefined } : prev))
  }

  const fetchModelsOnLeave = () => requestModelList(values.provider, values.baseUrl, values.apiKey)

  function validate(): FieldErrors {
    const found: FieldErrors = {}
    const custom = values.provider === 'custom'
    if (custom && !values.baseUrl.trim()) found.baseUrl = t('admin.ai.baseUrlRequired')
    if (custom && !values.model.trim()) found.model = t('admin.ai.modelRequired')
    if (spec?.apiKey === 'required' && !keyKept && !values.apiKey.trim()) found.apiKey = t('admin.ai.apiKeyRequired')
    // The number of requests at once needs no check: its field keeps a whole number from 1 to 16.
    return found
  }

  async function submit() {
    const found = validate()
    if (Object.values(found).some(Boolean)) {
      setErrors(found)
      return
    }
    try {
      await update.mutateAsync({
        provider: values.provider,
        model: values.model,
        baseUrl: values.baseUrl,
        apiKey: values.provider === 'ollama' ? '' : values.apiKey,
        maxConcurrency: values.maxConcurrency,
      })
    } catch {
      // The dialog stays open on the error DialogForm shows.
      return
    }
    toast.success(t('admin.ai.saved'))
    onClose()
  }

  // Addresses and model names: no capitals, corrections or spell-check underlines.
  const plainEntry = { autoCapitalize: 'none', hasAutoCorrect: false, hasSpellCheck: false } as const
  const baseUrlField = (
    <TextInput
      label={t('admin.ai.baseUrl')}
      description={values.provider === 'custom' ? undefined : t('admin.ai.baseUrlHint')}
      value={values.baseUrl}
      onChange={(value) => setField('baseUrl', value)}
      status={errors.baseUrl ? { type: 'error', message: errors.baseUrl } : undefined}
      width="100%"
      {...plainEntry}
      inputMode="url"
      // Leaving the address asks the service for its models (the input takes the extra props).
      {...({ onBlur: fetchModelsOnLeave } as Record<string, unknown>)}
    />
  )

  return (
    <DialogForm
      title={isConfigured ? t('admin.ai.editProvider') : t('admin.ai.configureProvider')}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('common.save')}
      submitting={update.isPending}
      error={update.error ? extractErrorMessage(update.error) : null}
    >
      <Selector
        label={t('admin.ai.provider')}
        options={PROVIDERS.map((p) => ({ value: p.value, label: providerLabel(p.value) }))}
        value={values.provider}
        onChange={(next) => next && changeProvider(next)}
        presentation="adaptive"
      />

      {values.provider === 'custom' && baseUrlField}

      <div className="flex flex-col gap-1">
        <TextInput
          label={t('admin.ai.model')}
          description={t('admin.ai.modelHint')}
          value={values.model}
          onChange={(value) => setField('model', value)}
          status={errors.model ? { type: 'error', message: errors.model } : undefined}
          isLoading={listModels.isPending}
          width="100%"
          {...plainEntry}
          aria-describedby={modelsFailed ? 'admin-ai-models-error' : undefined}
          // The service's models as the browser's own suggestions; any other name stays allowed.
          {...({ list: modelSuggestions.length > 0 ? 'admin-ai-model-suggestions' : undefined } as Record<string, unknown>)}
        />
        {modelSuggestions.length > 0 && (
          <datalist id="admin-ai-model-suggestions">
            {modelSuggestions.map((modelId) => <option key={modelId} value={modelId} />)}
          </datalist>
        )}
        {listModels.isPending && (
          <Text role="status" type="supporting" color="secondary">{t('admin.ai.modelsLoading')}</Text>
        )}
        {modelsFailed && (
          <Text id="admin-ai-models-error" aria-live="polite" type="supporting" color="secondary">
            {t('admin.ai.modelsLoadFailed')}
          </Text>
        )}
      </div>

      {spec?.apiKey !== 'none' && (
        <TextInput
          label={t('admin.ai.apiKey')}
          type="password"
          description={keyKept ? t('admin.ai.apiKeyHintPresent') : t('admin.ai.apiKeyHint')}
          value={values.apiKey}
          onChange={(value) => setField('apiKey', value)}
          status={errors.apiKey ? { type: 'error', message: errors.apiKey } : undefined}
          width="100%"
          // Not the member's password: no saved-password offer, and its models on leaving it.
          {...({ autoComplete: 'off', onBlur: fetchModelsOnLeave } as Record<string, unknown>)}
        />
      )}

      <Collapsible trigger={<Text weight="medium">{t('admin.ai.advanced')}</Text>} defaultIsOpen={false}>
        <div className="flex flex-col gap-4 pt-2">
          {values.provider !== 'custom' && baseUrlField}
          <NumberInput
            label={t('admin.ai.maxConcurrency')}
            description={t('admin.ai.maxConcurrencyHint')}
            value={values.maxConcurrency}
            // Out-of-range entries clamp and an emptied field goes back to its value, so it never
            // reports null; the fallback only satisfies the type.
            onChange={(value) => setField('maxConcurrency', value ?? values.maxConcurrency)}
            min={1}
            max={16}
            step={1}
            isIntegerOnly
            width="100%"
          />
        </div>
      </Collapsible>

      <div className="flex flex-col items-start gap-3">
        <Button
          type="button"
          variant="secondary"
          size="sm"
          className="picsou-touch-hit"
          label={t('admin.ai.test')}
          isLoading={testAi.isPending}
          onClick={() =>
            testAi.mutate({
              provider: values.provider,
              model: values.model,
              baseUrl: values.baseUrl,
              apiKey: values.provider === 'ollama' ? '' : values.apiKey,
            })
          }
        />
        <div className="w-full empty:hidden">
          <TestOutcome data={testAi.data} error={testAi.isError ? testAi.error : null} />
        </div>
      </div>
    </DialogForm>
  )
}
