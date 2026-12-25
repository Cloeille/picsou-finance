import '@testing-library/jest-dom/vitest'
import { useRef, useState } from 'react'
import { chooseSelectorOption, openSelector } from '@/test/astryx-selector'
import { describe, it, expect, beforeEach, vi } from 'vitest'
import { render, screen, fireEvent, waitFor, within } from '@testing-library/react'
import type { AdminAiModelsRequest, AdminAiRequest, AiModelsResult } from '@/features/admin/api'
import { useAppStore } from '@/stores/app-store'
import { AiCategorizationSection } from './AiCategorizationSection'

// Mutable state the mocked hooks read, so each test can vary returned data.
const state = vi.hoisted(() => ({
  testAiData: undefined as { ok: boolean; message: string } | undefined,
  testAiIsError: false,
  testAiError: null as Error | null,
  testAiMutate: vi.fn(),
  testAiReset: vi.fn(),
  updateMutateAsync: vi.fn(),
  updateIsSuccess: false,
  updateError: null as Error | null,
  listModelsFn: vi.fn<(body: AdminAiModelsRequest) => Promise<AiModelsResult>>(),
  listModelsReset: vi.fn(),
}))

// Keys come back as they are, followed by any interpolated values, so a test can tell them apart.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts ? [key, ...Object.values(opts).map(String)].join(' ') : key,
  }),
}))
const { toast } = vi.hoisted(() => ({ toast: { success: vi.fn(), error: vi.fn() } }))
vi.mock('sonner', () => ({ toast }))

vi.mock('@/features/admin/hooks', () => ({
  useUpdateAi: () => ({
    mutateAsync: state.updateMutateAsync,
    isPending: false,
    isError: !!state.updateError,
    isSuccess: state.updateIsSuccess,
    error: state.updateError,
  }),
  useTestAi: () => {
    const [cleared, setCleared] = useState(false)
    // A mutation re-renders its component, as TanStack does, so the shared result is read again.
    const [, rerender] = useState(0)
    const mutate = (body: AdminAiRequest) => {
      setCleared(false)
      rerender((n) => n + 1)
      state.testAiMutate(body)
    }
    const reset = () => {
      state.testAiReset()
      setCleared(true)
    }
    return {
      mutate,
      reset,
      isPending: false,
      isError: cleared ? false : state.testAiIsError,
      data: cleared ? undefined : state.testAiData,
      error: cleared ? null : state.testAiError,
    }
  },
  useListAiModels: () => {
    const [result, setResult] = useState<{
      isPending: boolean
      isError: boolean
      data: AiModelsResult | undefined
      error: Error | null
    }>({ isPending: false, isError: false, data: undefined, error: null })
    const seqRef = useRef(0)

    const mutate = (body: AdminAiModelsRequest) => {
      const seq = ++seqRef.current
      setResult({ isPending: true, isError: false, data: undefined, error: null })
      void Promise.resolve(state.listModelsFn(body)).then(
        (data) => {
          if (seq !== seqRef.current) return
          setResult({ isPending: false, isError: false, data, error: null })
        },
        (err: unknown) => {
          if (seq !== seqRef.current) return
          setResult({
            isPending: false,
            isError: true,
            data: undefined,
            error: err instanceof Error ? err : new Error(String(err)),
          })
        },
      )
    }

    const reset = () => {
      seqRef.current += 1
      state.listModelsReset()
      setResult({ isPending: false, isError: false, data: undefined, error: null })
    }

    return { ...result, mutate, reset }
  },
}))

const DEFAULT_SETTINGS = {
  provider: 'none',
  model: '',
  baseUrl: '',
  apiKeyPresent: false,
  maxConcurrency: 4,
}

const getProviderSelect = () => screen.getByRole('combobox', { name: 'admin.ai.provider' })
const chooseProvider = (label: string) => chooseSelectorOption(getProviderSelect, label)
const PROVIDER_LABELS: Record<string, string> = {
  anthropic: 'Anthropic',
  openai: 'OpenAI',
  gemini: 'Google Gemini',
  mistral: 'Mistral',
  openrouter: 'OpenRouter',
  ollama: 'Ollama',
  custom: 'admin.ai.providerCustom',
}
const choose = (provider: string) => chooseProvider(PROVIDER_LABELS[provider])
const baseUrl = () => screen.getByLabelText('admin.ai.baseUrl')
const model = () => screen.getByLabelText('admin.ai.model')
const concurrency = () => screen.getByLabelText('admin.ai.maxConcurrency')
const saveButton = () => screen.getByRole('button', { name: 'common.save' })

function getDatalistOptionValues(): string[] {
  const datalist = document.getElementById('admin-ai-model-suggestions')
  if (!datalist) return []
  return Array.from(datalist.querySelectorAll('option')).map((o) => o.getAttribute('value') ?? '')
}

describe('AiCategorizationSection', () => {
  beforeEach(() => {
    state.testAiData = undefined
    state.testAiIsError = false
    state.testAiError = null
    state.testAiMutate = vi.fn()
    state.testAiReset = vi.fn()
    state.updateMutateAsync = vi.fn().mockResolvedValue(undefined)
    state.updateIsSuccess = false
    state.updateError = null
    state.listModelsFn = vi.fn().mockResolvedValue({ ok: true, models: [] })
    state.listModelsReset = vi.fn()
    useAppStore.setState({ desktopMode: false })
    toast.success.mockClear()
  })

  it('shows empty state with an Add provider button when provider is none', () => {
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)

    expect(screen.getByText('admin.ai.empty')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'admin.ai.addProvider' })).toBeInTheDocument()
    expect(screen.queryByLabelText('admin.ai.model')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('admin.ai.baseUrl')).not.toBeInTheDocument()
    expect(screen.queryByText('admin.ai.test')).not.toBeInTheDocument()
  })

  it('opens the configuration form with all seven providers in order and with the new names, and can close it', async () => {
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)

    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    const list = await openSelector(getProviderSelect)
    expect(within(list).getAllByRole('option').map((o) => o.textContent?.trim())).toEqual([
      'Anthropic',
      'OpenAI',
      'Google Gemini',
      'Mistral',
      'OpenRouter',
      'Ollama',
      'admin.ai.providerCustom',
    ])
    fireEvent.keyDown(list, { key: 'Escape' })

    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    expect(screen.queryByRole('combobox', { name: 'admin.ai.provider' })).not.toBeInTheDocument()
    expect(screen.getByText('admin.ai.empty')).toBeInTheDocument()
  })

  it('fills base URL, model and parallel requests with each provider defaults when chosen', async () => {
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    expect(baseUrl()).toHaveValue('https://api.anthropic.com')
    expect(model()).toHaveValue('claude-haiku-5-5')
    expect(concurrency()).toHaveValue('8')

    const cases = [
      {
        provider: 'openai',
        baseUrl: 'https://api.openai.com',
        model: 'gpt-4o-mini',
        maxConcurrency: 8,
      },
      {
        provider: 'gemini',
        baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai',
        model: 'gemini-flash-latest',
        maxConcurrency: 4,
      },
      {
        provider: 'mistral',
        baseUrl: 'https://api.mistral.ai',
        model: 'mistral-small-latest',
        maxConcurrency: 4,
      },
      {
        provider: 'openrouter',
        baseUrl: 'https://openrouter.ai/api',
        model: 'anthropic/claude-3.5-haiku',
        maxConcurrency: 8,
      },
      {
        provider: 'ollama',
        baseUrl: 'http://ollama:11434',
        model: 'qwen3:0.6b',
        maxConcurrency: 4,
      },
      {
        provider: 'custom',
        baseUrl: '',
        model: '',
        maxConcurrency: 4,
      },
    ]

    for (const c of cases) {
      await choose(c.provider)
      expect(baseUrl()).toHaveValue(c.baseUrl)
      expect(model()).toHaveValue(c.model)
      expect(concurrency()).toHaveValue(String(c.maxConcurrency))
    }
  })

  it('pre-fills Ollama with http://localhost:11434 in desktop mode', async () => {
    useAppStore.setState({ desktopMode: true })
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    await choose('ollama')

    expect(baseUrl()).toHaveValue('http://localhost:11434')
    await waitFor(() => {
      expect(screen.queryByText('admin.ai.modelsLoading')).not.toBeInTheDocument()
    })
    expect(state.listModelsFn).toHaveBeenCalledWith({
      provider: 'ollama',
      baseUrl: 'http://localhost:11434',
      apiKey: '',
    })
  })

  it('starts each provider from its default base URL, even after the URL was edited', async () => {
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    await choose('openai')
    expect(baseUrl()).toHaveValue('https://api.openai.com')

    fireEvent.change(baseUrl(), { target: { value: 'https://proxy.example.com/v1' } })
    await choose('mistral')
    expect(baseUrl()).toHaveValue('https://api.mistral.ai')
  })

  it('restores the saved base URL and model when the user comes back to the saved provider', async () => {
    render(
      <AiCategorizationSection
        settings={{
          provider: 'custom',
          model: 'local-model',
          baseUrl: 'http://localhost:1234/v1',
          apiKeyPresent: false,
          maxConcurrency: 2,
        }}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))

    await choose('ollama')
    expect(baseUrl()).toHaveValue('http://ollama:11434')

    await choose('custom')
    expect(baseUrl()).toHaveValue('http://localhost:1234/v1')
    expect(model()).toHaveValue('local-model')
  })

  it('keeps working for an install saved with openai and its own base URL, and fills defaults when saved base URL is blank', async () => {
    const { rerender } = render(
      <AiCategorizationSection
        settings={{
          provider: 'openai',
          model: 'gpt-4o-mini',
          baseUrl: 'https://gateway.example.com/v1',
          apiKeyPresent: true,
          maxConcurrency: 8,
        }}
      />,
    )

    expect(screen.getByText('OpenAI')).toBeInTheDocument()
    expect(screen.getByText('admin.ai.summaryAddress https://gateway.example.com/v1')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    expect(screen.getByLabelText('admin.ai.baseUrl')).toHaveValue('https://gateway.example.com/v1')
    await waitFor(() => {
      expect(screen.queryByText('admin.ai.modelsLoading')).not.toBeInTheDocument()
    })

    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))

    rerender(
      <AiCategorizationSection
        settings={{
          provider: 'openai',
          model: 'gpt-4o-mini',
          baseUrl: '',
          apiKeyPresent: true,
          maxConcurrency: 8,
        }}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    expect(screen.getByLabelText('admin.ai.baseUrl')).toHaveValue('https://api.openai.com')
    await waitFor(() => {
      expect(screen.queryByText('admin.ai.modelsLoading')).not.toBeInTheDocument()
    })
  })

  it('shows a clear summary card when a provider is configured with its API key saved', () => {
    render(
      <AiCategorizationSection
        settings={{
          provider: 'anthropic',
          model: 'claude-haiku-4-5',
          baseUrl: '',
          apiKeyPresent: true,
          maxConcurrency: 8,
        }}
      />,
    )

    expect(screen.getByText('Anthropic')).toBeInTheDocument()
    expect(screen.getByText('admin.ai.statusActive')).toBeInTheDocument()
    expect(screen.getByText('admin.ai.summaryModel claude-haiku-4-5')).toBeInTheDocument()
    // The default address goes unsaid; the key never shows outside the dialog.
    expect(screen.queryByText(/admin\.ai\.summaryAddress/)).not.toBeInTheDocument()
    expect(screen.queryByLabelText('admin.ai.apiKey')).not.toBeInTheDocument()
  })

  it('names the default model in the summary when none is stored', () => {
    render(
      <AiCategorizationSection
        settings={{ ...DEFAULT_SETTINGS, provider: 'anthropic', model: '', apiKeyPresent: true }}
      />,
    )
    expect(screen.getByText('admin.ai.summaryModel claude-haiku-5-5')).toBeInTheDocument()
  })

  it("leaves the service's default address unsaid in the summary", () => {
    render(
      <AiCategorizationSection
        settings={{ ...DEFAULT_SETTINGS, provider: 'ollama', model: 'qwen3:0.6b', baseUrl: 'http://ollama:11434' }}
      />,
    )
    expect(screen.getByText('admin.ai.summaryModel qwen3:0.6b')).toBeInTheDocument()
    expect(screen.queryByText(/admin\.ai\.summaryAddress/)).not.toBeInTheDocument()
  })

  it('offers the connection test in the dialog only, not on the summary card', () => {
    state.testAiData = { ok: true, message: 'Connected.' }
    render(<AiCategorizationSection settings={{ ...DEFAULT_SETTINGS, provider: 'anthropic', apiKeyPresent: true }} />)
    expect(screen.queryByRole('button', { name: 'admin.ai.test' })).not.toBeInTheDocument()
    expect(screen.queryByText('admin.ai.testOk')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    expect(screen.getByRole('button', { name: 'admin.ai.test' })).toBeInTheDocument()
  })

  it('renders the success message when testAi returns ok: true', () => {
    state.testAiData = { ok: true, message: 'Connected.' }
    render(<AiCategorizationSection settings={{ ...DEFAULT_SETTINGS, provider: 'anthropic' }} />)
    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    expect(screen.getByText('admin.ai.testOk')).toBeInTheDocument()
    // The server's English sentence stays out of a translated page.
    expect(screen.queryByText('Connected.')).not.toBeInTheDocument()
  })

  it('renders an error alert when testAi returns ok: false', () => {
    state.testAiData = { ok: false, message: 'Invalid API key.' }
    render(<AiCategorizationSection settings={{ ...DEFAULT_SETTINGS, provider: 'anthropic' }} />)
    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    // Scoped to the outcome: Astryx keeps a page-wide live region of its own between tests.
    const alert = screen.getByText('Invalid API key.').closest('[role="alert"]')
    expect(alert).toHaveTextContent('admin.ai.testFailed')
  })

  it('does not render an API key input when editing an ollama provider', async () => {
    render(<AiCategorizationSection settings={{ ...DEFAULT_SETTINGS, provider: 'ollama' }} />)
    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    expect(screen.queryByLabelText('admin.ai.apiKey')).not.toBeInTheDocument()
    await waitFor(() => {
      expect(screen.queryByText('admin.ai.modelsLoading')).not.toBeInTheDocument()
    })
  })

  it('shows password input and apiKeyHintPresent when editing a provider with a saved key', async () => {
    render(
      <AiCategorizationSection
        settings={{ ...DEFAULT_SETTINGS, provider: 'openai', apiKeyPresent: true }}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    const apiKeyInput = screen.getByLabelText('admin.ai.apiKey')
    expect(apiKeyInput).toHaveAttribute('type', 'password')
    expect(screen.getByText('admin.ai.apiKeyHintPresent')).toBeInTheDocument()
    await waitFor(() => {
      expect(screen.queryByText('admin.ai.modelsLoading')).not.toBeInTheDocument()
    })
  })

  it('loads model suggestions on open for a saved provider with a kept key and keeps a custom saved model', async () => {
    state.listModelsFn = vi.fn().mockResolvedValue({
      ok: true,
      models: ['claude-haiku-4-5', 'claude-sonnet-4-5'],
    })

    render(
      <AiCategorizationSection
        settings={{
          provider: 'anthropic',
          model: 'claude-custom-snapshot',
          baseUrl: '',
          apiKeyPresent: true,
          maxConcurrency: 8,
        }}
      />,
    )

    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))

    await waitFor(() => {
      expect(getDatalistOptionValues()).toEqual(['claude-haiku-4-5', 'claude-sonnet-4-5'])
    })
    expect(state.listModelsFn).toHaveBeenCalledWith({
      provider: 'anthropic',
      baseUrl: 'https://api.anthropic.com',
      apiKey: '',
    })
    expect(model()).toHaveValue('claude-custom-snapshot')
  })

  it('loads model suggestions after leaving the API key field and shows a loading indicator while pending', async () => {
    let resolveList!: (value: AiModelsResult) => void
    state.listModelsFn = vi.fn().mockImplementation(
      () =>
        new Promise<AiModelsResult>((resolve) => {
          resolveList = resolve
        }),
    )

    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    // Leaving base URL without a key does not trigger a fetch for anthropic
    fireEvent.blur(screen.getByLabelText('admin.ai.baseUrl'))
    expect(state.listModelsFn).not.toHaveBeenCalled()

    const apiKeyInput = screen.getByLabelText('admin.ai.apiKey')
    fireEvent.change(apiKeyInput, { target: { value: 'sk-test-key' } })
    fireEvent.blur(apiKeyInput)

    expect(state.listModelsFn).toHaveBeenCalledWith({
      provider: 'anthropic',
      baseUrl: 'https://api.anthropic.com',
      apiKey: 'sk-test-key',
    })
    expect(screen.getByText('admin.ai.modelsLoading')).toBeInTheDocument()

    resolveList({ ok: true, models: ['claude-haiku-4-5', 'claude-sonnet-4-5'] })

    await waitFor(() => {
      expect(getDatalistOptionValues()).toEqual(['claude-haiku-4-5', 'claude-sonnet-4-5'])
    })
    expect(screen.queryByText('admin.ai.modelsLoading')).not.toBeInTheDocument()
  })

  it('loads model suggestions immediately after choosing ollama', async () => {
    state.listModelsFn = vi.fn().mockResolvedValue({
      ok: true,
      models: ['qwen3:0.6b', 'llama3.2:3b'],
    })

    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    await choose('ollama')

    await waitFor(() => {
      expect(getDatalistOptionValues()).toEqual(['qwen3:0.6b', 'llama3.2:3b'])
    })
    expect(state.listModelsFn).toHaveBeenCalledWith({
      provider: 'ollama',
      baseUrl: 'http://ollama:11434',
      apiKey: '',
    })
  })

  it('shows a muted hint and keeps the model input editable when model listing returns ok: false or rejects', async () => {
    state.listModelsFn = vi
      .fn()
      .mockResolvedValueOnce({ ok: false, message: 'Unauthorized', models: [] })
      .mockRejectedValueOnce(new Error('Network error'))

    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    const modelInput = screen.getByLabelText('admin.ai.model')
    expect(modelInput.getAttribute('aria-describedby') ?? '').not.toContain('admin-ai-models-error')

    const apiKeyInput = screen.getByLabelText('admin.ai.apiKey')
    fireEvent.change(apiKeyInput, { target: { value: 'sk-bad-key' } })
    fireEvent.blur(apiKeyInput)

    await waitFor(() => {
      expect(screen.getByText('admin.ai.modelsLoadFailed')).toBeInTheDocument()
    })
    const failedHint = screen.getByText('admin.ai.modelsLoadFailed')
    expect(failedHint).toHaveAttribute('id', 'admin-ai-models-error')
    expect(failedHint).toHaveAttribute('aria-live', 'polite')
    expect(modelInput.getAttribute('aria-describedby')).toContain('admin-ai-models-error')
    expect(failedHint.closest('[role="alert"]')).toBeNull()

    fireEvent.change(modelInput, { target: { value: 'my-manual-model' } })
    expect(modelInput).toHaveValue('my-manual-model')

    // Reject path also shows the muted line and keeps the field editable
    fireEvent.change(apiKeyInput, { target: { value: 'sk-network-fail' } })
    fireEvent.blur(apiKeyInput)

    await waitFor(() => {
      expect(screen.getByText('admin.ai.modelsLoadFailed')).toBeInTheDocument()
    })
    expect(modelInput).toHaveValue('my-manual-model')
  })

  it('blocks save and shows apiKeyRequired error when provider changed and api key is blank', async () => {
    render(
      <AiCategorizationSection
        settings={{ provider: 'anthropic', model: '', baseUrl: '', apiKeyPresent: true, maxConcurrency: 8 }}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))

    await choose('openai')

    fireEvent.click(saveButton())

    await waitFor(() => {
      expect(state.updateMutateAsync).not.toHaveBeenCalled()
    })
    expect(screen.getByLabelText('admin.ai.apiKey')).toHaveAccessibleDescription(expect.stringContaining('admin.ai.apiKeyRequired'))
  })

  it('requires a base URL for custom provider and allows saving custom with a blank API key', async () => {
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    await choose('custom')

    // Cannot save custom with a blank base URL
    fireEvent.click(saveButton())

    await waitFor(() => {
      expect(baseUrl()).toHaveAccessibleDescription(expect.stringContaining('admin.ai.baseUrlRequired'))
    })
    expect(state.updateMutateAsync).not.toHaveBeenCalled()

    // Filling base URL allows saving with a blank API key (and triggers model list on blur)
    const baseUrlInput = screen.getByLabelText('admin.ai.baseUrl')
    fireEvent.change(baseUrlInput, { target: { value: 'https://vllm.example.com/v1' } })
    fireEvent.blur(baseUrlInput)
    expect(state.listModelsFn).toHaveBeenCalledWith({
      provider: 'custom',
      baseUrl: 'https://vllm.example.com/v1',
      apiKey: '',
    })

    fireEvent.change(screen.getByLabelText('admin.ai.model'), {
      target: { value: 'local-model-id' },
    })
    fireEvent.click(saveButton())

    await waitFor(() => {
      expect(state.updateMutateAsync).toHaveBeenCalledWith({
        provider: 'custom',
        model: 'local-model-id',
        baseUrl: 'https://vllm.example.com/v1',
        apiKey: '',
        maxConcurrency: 4,
      })
    })
  })

  it('closes the form automatically after saving', async () => {
    render(
      <AiCategorizationSection
        settings={{ provider: 'anthropic', model: 'claude-haiku-4-5', baseUrl: '', apiKeyPresent: true, maxConcurrency: 8 }}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    expect(screen.getByLabelText('admin.ai.model')).toBeInTheDocument()

    fireEvent.click(saveButton())

    await waitFor(() => {
      expect(state.updateMutateAsync).toHaveBeenCalledOnce()
    })
    await waitFor(() => expect(screen.queryByLabelText('admin.ai.model')).not.toBeInTheDocument())
    expect(toast.success).toHaveBeenCalledWith('admin.ai.saved')
  })

  it('removes the configured provider after confirmation', async () => {
    render(
      <AiCategorizationSection
        settings={{ provider: 'anthropic', model: 'claude-haiku-4-5', baseUrl: '', apiKeyPresent: true, maxConcurrency: 8 }}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.removeProvider' }))
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.remove' }))

    await waitFor(() => {
      expect(state.updateMutateAsync).toHaveBeenCalledWith({
        provider: 'none',
        model: '',
        baseUrl: '',
        apiKey: '',
        maxConcurrency: 4,
      })
    })
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith('admin.ai.removed'))
  })

  it('clears a typed API key when switching from Anthropic to custom or Ollama', async () => {
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    fireEvent.change(screen.getByLabelText('admin.ai.apiKey'), { target: { value: 'sk-test-key' } })
    await choose('custom')
    expect(screen.getByLabelText('admin.ai.apiKey')).toHaveValue('')

    fireEvent.change(screen.getByLabelText('admin.ai.baseUrl'), {
      target: { value: 'https://vllm.example.com/v1' },
    })
    fireEvent.change(screen.getByLabelText('admin.ai.model'), {
      target: { value: 'local-model-id' },
    })
    fireEvent.click(saveButton())

    await waitFor(() => {
      expect(state.updateMutateAsync).toHaveBeenCalledWith({
        provider: 'custom',
        model: 'local-model-id',
        baseUrl: 'https://vllm.example.com/v1',
        apiKey: '',
        maxConcurrency: 4,
      })
    })

    // Reopen, type a key for Anthropic, switch to Ollama, test and save: both send blank apiKey
    state.updateMutateAsync.mockClear()
    await waitFor(() => expect(screen.queryByLabelText('admin.ai.model')).not.toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))
    fireEvent.change(screen.getByLabelText('admin.ai.apiKey'), { target: { value: 'sk-test-key' } })
    await choose('ollama')

    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.test' }))
    expect(state.testAiMutate).toHaveBeenCalledWith({
      provider: 'ollama',
      model: 'qwen3:0.6b',
      baseUrl: 'http://ollama:11434',
      apiKey: '',
    })

    fireEvent.click(saveButton())
    await waitFor(() => {
      expect(state.updateMutateAsync).toHaveBeenCalledWith({
        provider: 'ollama',
        model: 'qwen3:0.6b',
        baseUrl: 'http://ollama:11434',
        apiKey: '',
        maxConcurrency: 4,
      })
    })
  })

  it('requires a model for custom provider and keeps the form open without unhandled rejection when save fails', async () => {
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    await choose('custom')
    fireEvent.change(screen.getByLabelText('admin.ai.baseUrl'), {
      target: { value: 'https://vllm.example.com/v1' },
    })
    fireEvent.click(saveButton())

    await waitFor(() => {
      expect(model()).toHaveAccessibleDescription(expect.stringContaining('admin.ai.modelRequired'))
    })
    expect(state.updateMutateAsync).not.toHaveBeenCalled()

    // Filling model clears the error; a failed save keeps the form open without throwing
    state.updateMutateAsync.mockRejectedValueOnce(new Error('Server error'))
    fireEvent.change(screen.getByLabelText('admin.ai.model'), { target: { value: 'local-model' } })
    expect(model()).not.toHaveAccessibleDescription(expect.stringContaining('admin.ai.modelRequired'))

    fireEvent.click(saveButton())
    await waitFor(() => {
      expect(state.updateMutateAsync).toHaveBeenCalledOnce()
    })
    expect(screen.getByLabelText('admin.ai.model')).toBeInTheDocument()
  })

  it('does not send a duplicate model-list request on blur while the same request is pending', () => {
    state.listModelsFn = vi.fn().mockImplementation(() => new Promise<AiModelsResult>(() => {}))

    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    const apiKeyInput = screen.getByLabelText('admin.ai.apiKey')
    const baseUrlInput = screen.getByLabelText('admin.ai.baseUrl')
    fireEvent.change(apiKeyInput, { target: { value: 'sk-test-key' } })
    fireEvent.blur(apiKeyInput)
    fireEvent.blur(baseUrlInput)

    expect(state.listModelsFn).toHaveBeenCalledTimes(1)
  })

  it('clears a shown connection test result after changing provider', async () => {
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))

    state.testAiData = { ok: true, message: 'Connected.' }
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.test' }))
    expect(screen.getByText('admin.ai.testOk')).toBeInTheDocument()

    await choose('openai')
    expect(screen.queryByText('admin.ai.testOk')).not.toBeInTheDocument()
  })

  it('keeps parallel requests within 1 to 16, behind Advanced', async () => {
    render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))
    const advanced = screen.getByRole('button', { name: 'admin.ai.advanced' })
    expect(advanced).toHaveAttribute('aria-expanded', 'false')
    fireEvent.click(advanced)

    fireEvent.change(screen.getByLabelText('admin.ai.apiKey'), { target: { value: 'sk-test-key' } })
    fireEvent.change(concurrency(), { target: { value: '40' } })
    fireEvent.blur(concurrency())
    expect(concurrency()).toHaveValue('16')
    fireEvent.click(saveButton())

    await waitFor(() => {
      expect(state.updateMutateAsync).toHaveBeenCalledWith(expect.objectContaining({ maxConcurrency: 16 }))
    })
  })

  it('fetches models with a kept key only when the base URL matches the saved origin', async () => {
    render(
      <AiCategorizationSection
        settings={{
          provider: 'anthropic',
          model: 'claude-haiku-4-5',
          baseUrl: '',
          apiKeyPresent: true,
          maxConcurrency: 8,
        }}
      />,
    )

    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    await waitFor(() => {
      expect(screen.queryByText('admin.ai.modelsLoading')).not.toBeInTheDocument()
    })
    expect(state.listModelsFn).toHaveBeenCalledTimes(1)
    expect(state.listModelsFn).toHaveBeenLastCalledWith({
      provider: 'anthropic',
      baseUrl: 'https://api.anthropic.com',
      apiKey: '',
    })

    state.listModelsFn.mockClear()
    const baseUrlInput = screen.getByLabelText('admin.ai.baseUrl')
    fireEvent.change(baseUrlInput, { target: { value: 'https://other.example.com/v1' } })
    fireEvent.blur(baseUrlInput)
    expect(state.listModelsFn).not.toHaveBeenCalled()

    // Same origin as the saved default allows using the kept key again
    fireEvent.change(baseUrlInput, { target: { value: 'https://api.anthropic.com/v1' } })
    fireEvent.blur(baseUrlInput)
    await waitFor(() => {
      expect(state.listModelsFn).toHaveBeenCalledTimes(1)
    })
    expect(state.listModelsFn).toHaveBeenCalledWith({
      provider: 'anthropic',
      baseUrl: 'https://api.anthropic.com/v1',
      apiKey: '',
    })

    // A blank base URL means the default of the provider, as the backend reads it
    state.listModelsFn.mockClear()
    fireEvent.change(baseUrlInput, { target: { value: '   ' } })
    fireEvent.blur(baseUrlInput)
    await waitFor(() => {
      expect(state.listModelsFn).toHaveBeenCalledTimes(1)
    })
  })

  it('sends maxConcurrency 8 for a new Anthropic provider and preserves the stored value when editing', async () => {
    const { rerender } = render(<AiCategorizationSection settings={DEFAULT_SETTINGS} />)
    fireEvent.click(screen.getByRole('button', { name: 'admin.ai.addProvider' }))
    fireEvent.change(screen.getByLabelText('admin.ai.apiKey'), { target: { value: 'sk-test-key' } })
    fireEvent.click(saveButton())

    await waitFor(() => {
      expect(state.updateMutateAsync).toHaveBeenCalledWith({
        provider: 'anthropic',
        model: 'claude-haiku-5-5',
        baseUrl: 'https://api.anthropic.com',
        apiKey: 'sk-test-key',
        maxConcurrency: 8,
      })
    })

    state.updateMutateAsync.mockClear()
    rerender(
      <AiCategorizationSection
        settings={{
          provider: 'anthropic',
          model: 'claude-haiku-4-5',
          baseUrl: '',
          apiKeyPresent: true,
          maxConcurrency: 12,
        }}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    await waitFor(() => {
      expect(screen.queryByText('admin.ai.modelsLoading')).not.toBeInTheDocument()
    })
    fireEvent.click(saveButton())

    await waitFor(() => {
      expect(state.updateMutateAsync).toHaveBeenCalledWith({
        provider: 'anthropic',
        model: 'claude-haiku-4-5',
        baseUrl: 'https://api.anthropic.com',
        apiKey: '',
        maxConcurrency: 12,
      })
    })
  })
})
