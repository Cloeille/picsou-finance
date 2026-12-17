import { useState } from 'react'
import { useNavigate } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Button as AstryxButton } from '@astryxdesign/core/Button'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { Button } from '@/components/ui/button'
import { AlertBanner } from '@/components/shared/AlertBanner'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { TradeRepublicLogin } from '@/components/sync/TradeRepublicLogin'
import { CryptoWalletForm } from '@/components/sync/CryptoWalletForm'
import { CryptoExchangeForm } from '@/components/sync/CryptoExchangeForm'
import { InstitutionSearch } from '@/components/sync/InstitutionSearch'
import { ReportConnectorIssueButton } from '@/components/sync/ReportConnectorIssueButton'
import { extractTypedErrorCode } from '@/lib/connector-report'
import { getErrorDetail, formatApiError } from '@/lib/errors'
import { isHttpUrl } from '@/lib/utils'
import {
  useInitiateBankSync,
  useRevolutStatus,
  useConfirmRevolutSync,
  useFinaryConnectionStatus,
  useFinaryLogin,
  useCheckFinaryTotp,
} from '@/features/sync/hooks'
import {
  FinaryMappingStep,
  FinaryResultStep,
  FinaryStepIndicator,
  FinaryUploadZone,
} from '@/components/sync/FinaryImportSteps'
import { useConnectorError } from '@/features/sync/use-connector-error'
import { useFinaryImport } from '@/features/sync/use-finary-import'
import { RevolutCredentialsForm, type RevolutCredentials } from '@/components/sync/RevolutCredentialsForm'
import { useRevolutDiscovery, useRevolutWebview } from '@/features/sync/use-revolut-discovery'
import { RevolutSelectionCard } from '@/components/sync/RevolutSelectionCard'
import { revolutPhaseLabel } from '@/features/sync/revolut-phase'
import {
  buildEnableBankingCallbackPath,
  openDesktopEnableBankingAuth,
  shouldUseDesktopEnableBankingWindow,
} from '@/features/desktop/enable-banking'
import { useAppStore } from '@/stores/app-store'
import {
  ArrowRight,
  ArrowLeft,
  CircleNotch,
  CheckCircle,
  Eye,
  EyeSlash,
  ArrowsClockwise,
  Warning,
} from '@phosphor-icons/react'


// ---------------------------------------------------------------------------
// Shared: Back button + Success state
// ---------------------------------------------------------------------------

export function BackButton({ onClick }: { onClick: () => void }) {
  const { t } = useTranslation()
  return (
    // Pulled left by its own inset, so the arrow lines up with the content under it.
    <div className="-ml-2 self-start">
      <AstryxButton label={t('common.back')} variant="ghost" size="sm" icon={<Icon icon={ArrowLeft} />} onClick={onClick} />
    </div>
  )
}

export function SuccessState({ message }: { message: string }) {
  return (
    <div className="flex flex-col items-center gap-3 py-10 text-center">
      <CheckCircle className="size-8 text-emerald-700 dark:text-emerald-400" />
      <p className="text-sm font-medium">{message}</p>
    </div>
  )
}

// ---------------------------------------------------------------------------
// Wizard: Banques
// ---------------------------------------------------------------------------

export interface PickedInstitution {
  id: string
  name: string
}

interface BankWizardProps {
  /** What the member typed in the source list, so the bank search starts from it. */
  initialQuery?: string
  /**
   * The bank picked in the search, until the member agrees to leave for its site: the redirect
   * takes them out of Picsou, so it waits for a button that says so rather than the pick itself.
   * Held by the dialog, whose steps tell the search (which institution) from the authorisation.
   */
  institution: PickedInstitution | null
  onInstitution: (institution: PickedInstitution | null) => void
  onDone: () => void
  onBack: () => void
}

export function BankWizard({ initialQuery, institution, onInstitution, onDone, onBack }: BankWizardProps) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const { error, errorCode, setError } = useConnectorError()
  const initiateMutation = useInitiateBankSync()
  const [authWindowOpen, setAuthWindowOpen] = useState(false)

  function handleConnect(institutionId: string, institutionName: string) {
    setError(null)
    initiateMutation.mutate(
      { institutionId, institutionName },
      {
        onSuccess: (data) => {
          if (!isHttpUrl(data.authLink)) {
            setError(t('sync.banks.initiateError'))
            return
          }
          if (!shouldUseDesktopEnableBankingWindow(desktopMode)) {
            window.location.href = data.authLink
            return
          }
          setAuthWindowOpen(true)
          void openDesktopEnableBankingAuth(data.authLink)
            .then((outcome) => {
              if (outcome.status === 'callback') {
                onDone()
                navigate(buildEnableBankingCallbackPath(outcome.query), { replace: true })
              }
            })
            .catch((err: unknown) => {
              setError(
                formatApiError(err, t, 'sync.banks.initiateError'),
                extractTypedErrorCode(err),
              )
            })
            .finally(() => {
              setAuthWindowOpen(false)
            })
        },
        onError: (err: unknown) => {
          setError(
            formatApiError(err, t, 'sync.banks.initiateError'),
            extractTypedErrorCode(err),
          )
        },
      },
    )
  }

  return (
    <>
      <BackButton
        onClick={() => {
          if (!institution) return onBack()
          setError(null)
          onInstitution(null)
        }}
      />
      <div className="space-y-4">
        {error && (
          <AlertBanner
            onDismiss={() => setError(null)}
            action={<ReportConnectorIssueButton connectorId="enable-banking" errorCode={errorCode} />}
          >
            {error}
          </AlertBanner>
        )}
        {institution && (
          <AuthorizeBank
            name={institution.name}
            pending={initiateMutation.isPending || authWindowOpen}
            onContinue={() => handleConnect(institution.id, institution.name)}
          />
        )}
        {/* Kept mounted while the bank is confirmed, so Back returns to the same search. */}
        <div hidden={institution !== null}>
          <InstitutionSearch
            layout="modal"
            initialQuery={initialQuery}
            onConnect={(id, name) => onInstitution({ id, name })}
            connecting={false}
          />
        </div>
      </div>
    </>
  )
}

/** The "allow access" step: where the member is going and what Picsou will read, before they go. */
function AuthorizeBank({ name, pending, onContinue }: { name: string; pending: boolean; onContinue: () => void }) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col gap-3">
      <Heading level={3}>{t('addAccount.authorize.title', { bank: name })}</Heading>
      <Text>{t('addAccount.authorize.redirect', { bank: name })}</Text>
      <Text type="supporting" color="secondary">{t('addAccount.authorize.scope')}</Text>
      <div className="mt-2 flex justify-end">
        <AstryxButton
          label={t('addAccount.authorize.continue', { bank: name })}
          variant="primary"
          isLoading={pending}
          // The bank's own site opens next: the arrow out of the box says Picsou is left.
          endContent={<Icon icon="externalLink" />}
          onClick={onContinue}
        />
      </div>
    </div>
  )
}

// ---------------------------------------------------------------------------
// Wizard: Exchanges
// ---------------------------------------------------------------------------

export function ExchangeWizard({ onDone, onBack }: { onDone: () => void; onBack: () => void }) {
  return (
    <>
      <BackButton onClick={onBack} />
      <CryptoExchangeForm variant="modal" onSuccess={onDone} />
    </>
  )
}

// ---------------------------------------------------------------------------
// Wizard: Wallets
// ---------------------------------------------------------------------------

export function WalletWizard({ onDone, onBack }: { onDone: () => void; onBack: () => void }) {
  return (
    <>
      <BackButton onClick={onBack} />
      <CryptoWalletForm variant="modal" onSuccess={onDone} />
    </>
  )
}

// ---------------------------------------------------------------------------
// Wizard: Trade Republic
// ---------------------------------------------------------------------------

export function TradeRepublicWizard({ onDone, onBack }: { onDone: () => void; onBack: () => void }) {
  return (
    <>
      <BackButton onClick={onBack} />
      <TradeRepublicLogin variant="modal" onConnected={onDone} />
    </>
  )
}

// ---------------------------------------------------------------------------
// Wizard: Revolut (on-demand phone+passcode sync — mirrors TradeRepublicWizard)
// ---------------------------------------------------------------------------

const EMPTY_REVOLUT_CREDENTIALS: RevolutCredentials = { phoneNumber: '', passcode: '', remember: false }

export function RevolutWizard({ onDone, onBack }: { onDone: () => void; onBack: () => void }) {
  const { t } = useTranslation()
  const [credentials, setCredentials] = useState<RevolutCredentials>(EMPTY_REVOLUT_CREDENTIALS)
  // Set once a discovery completes successfully; distinguishes a fresh mount (no result yet,
  // possibly stale cached progress from an earlier discovery elsewhere) from an actual result.
  const [resultReady, setResultReady] = useState(false)

  const { data: status } = useRevolutStatus()
  const confirmSync = useConfirmRevolutSync()

  const { errorMsg, errorCode, setErrorMsg, isSyncing, progress, startPending, startDiscovery, attachDiscovery } = useRevolutDiscovery({
    onStart: () => setResultReady(false),
    onFinished: () => setResultReady(true),
  })

  const { webviewState, webviewInProgress, webviewStarting, startWebview, cancelWebview } = useRevolutWebview({
    onStart: () => {
      setErrorMsg(null)
      setResultReady(false)
    },
    onSyncing: () => attachDiscovery(),
    onError: (msg, code) => setErrorMsg(msg, code),
  })

  const remembered = status?.remembered ?? false
  const webviewSupported = status?.webviewLoginSupported === true
  const busy = isSyncing || startPending || webviewStarting || webviewInProgress

  function handleQuickSync() {
    startDiscovery({})
  }

  function handleFormSync(e: React.FormEvent) {
    e.preventDefault()
    if (!credentials.phoneNumber || credentials.passcode.length !== 6) return
    startDiscovery({ phoneNumber: credentials.phoneNumber, passcode: credentials.passcode })
  }

  function handleConfirm(selectedExternalIds: string[]) {
    confirmSync.mutate(
      { selectedExternalIds, remember: credentials.remember, voluntary: true },
      {
        onSuccess: onDone,
        onError: (err: unknown) => setErrorMsg(formatApiError(err, t), extractTypedErrorCode(err)),
      },
    )
  }

  // Add-account is purely additive: only offer accounts not already imported.
  const newAccounts = (progress.data?.discovered ?? []).filter((d) => !d.alreadyImported)

  if (resultReady && newAccounts.length === 0) {
    return (
      <>
        <BackButton onClick={onBack} />
        <SuccessState message={t('sync.revolut.selection.allImported')} />
      </>
    )
  }

  return (
    <>
      <BackButton onClick={onBack} />
      <div className="space-y-4">
        {errorMsg && (
          <AlertBanner
            icon={<Warning className="size-4 shrink-0" />}
            onDismiss={() => setErrorMsg(null)}
            action={<ReportConnectorIssueButton connectorId="revolut" errorCode={errorCode} />}
          >
            {errorMsg}
          </AlertBanner>
        )}

        {webviewInProgress && (
          <div className="flex items-center gap-3 rounded-lg bg-muted/50 px-3 py-2 text-sm text-muted-foreground">
            <CircleNotch className="size-4 animate-spin shrink-0" />
            <div className="flex-1 space-y-0.5">
              <p className="text-foreground">
                {webviewState === 'FETCHING'
                  ? t('sync.revolut.webview.fetching')
                  : t('sync.revolut.webview.waiting')}
              </p>
              {webviewState === 'WAITING' && (
                <p className="text-sm text-muted-foreground">{t('sync.revolut.webview.waitingHint')}</p>
              )}
            </div>
            {webviewState === 'WAITING' && (
              <Button type="button" variant="outline" size="sm" onClick={cancelWebview}>
                {t('common.cancel')}
              </Button>
            )}
          </div>
        )}

        {isSyncing && (
          <div className="flex items-center gap-2 rounded-lg bg-muted/50 px-3 py-2 text-sm text-muted-foreground">
            <CircleNotch className="size-4 animate-spin shrink-0" />
            {revolutPhaseLabel(t, progress.data)}
          </div>
        )}

        {resultReady && newAccounts.length > 0 && (
          <RevolutSelectionCard
            discovered={newAccounts}
            confirming={confirmSync.isPending}
            onConfirm={handleConfirm}
          />
        )}

        {!resultReady && !webviewInProgress && (
          webviewSupported ? (
            <div className="space-y-3">
              <p className="text-sm text-muted-foreground">{t('sync.revolut.webview.hint')}</p>
              <Button type="button" onClick={() => void startWebview()} disabled={busy} className="w-full">
                {webviewStarting ? <CircleNotch className="size-4 animate-spin" /> : <ArrowsClockwise className="size-4" />}
                {webviewStarting ? t('sync.revolut.syncing') : t('sync.revolut.webview.connect')}
              </Button>
            </div>
          ) : remembered ? (
            <Button onClick={handleQuickSync} disabled={busy} className="w-full">
              {busy ? <CircleNotch className="size-4 animate-spin" /> : <ArrowsClockwise className="size-4" />}
              {busy ? t('sync.revolut.syncing') : t('sync.revolut.sync')}
            </Button>
          ) : (
            <RevolutCredentialsForm
              variant="modal"
              value={credentials}
              onChange={setCredentials}
              onSubmit={handleFormSync}
              busy={busy}
            />
          )
        )}
      </div>
    </>
  )
}

// ---------------------------------------------------------------------------
// Wizard: Finary (3-step: Login/Upload → Mapping → Results)
// ---------------------------------------------------------------------------

export function FinaryWizard({ onDone, onBack }: { onDone: () => void; onBack: () => void }) {
  const { t } = useTranslation()
  const { data: connectionStatus } = useFinaryConnectionStatus()
  const loginMutation = useFinaryLogin()
  const checkTotpMutation = useCheckFinaryTotp()

  const isConnected = connectionStatus?.connected ?? false

  const wizard = useFinaryImport({
    errorMessage: (err) => formatApiError(err, t, 'common.retry'),
  })
  const { step, previewData, mappings, importResult, loading, error, totpRequired, totpCode } = wizard

  // Login form state
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [showPassword, setShowPassword] = useState(false)

  function handleLogin(e: React.FormEvent) {
    e.preventDefault()
    if (!email || !password) return
    wizard.setLoading(true)
    wizard.setError(null)
    loginMutation.mutate(
      { email, password },
      {
        onSuccess: () => {
          setEmail('')
          setPassword('')
          checkTotpMutation.mutate(undefined, {
            onSuccess: ({ totpRequired }) => {
              wizard.setLoading(false)
              if (totpRequired) {
                wizard.setTotpRequired(true)
              } else {
                wizard.previewApiSync()
              }
            },
            onError: (err: unknown) => {
              wizard.setLoading(false)
              wizard.setError(getErrorDetail(err) || t('common.retry'))
            },
          })
        },
        onError: () => {
          wizard.setLoading(false)
        },
      },
    )
  }

  return (
    <>
      <BackButton onClick={onBack} />

      <FinaryStepIndicator step={step} variant="modal" />

      {/* Error banner */}
      {error && (
        <AlertBanner className="mb-4" onDismiss={() => wizard.setError(null)}>{error}</AlertBanner>
      )}

      {/* Step 1: Login form (not connected) OR Sync (connected) */}
      {step === 1 && (
        <div className="space-y-4">
          {!isConnected ? (
            /* Login form */
            <form onSubmit={handleLogin} className="space-y-3">
              <div className="space-y-1">
                <Label htmlFor="finary-email">{t('sync.finary.email')}</Label>
                <Input
                  id="finary-email"
                  type="email"
                  value={email}
                  onChange={(e) => setEmail(e.target.value)}
                  placeholder={t('sync.finary.emailPlaceholder')}
                  required
                  autoFocus
                />
              </div>
              <div className="space-y-1">
                <Label htmlFor="finary-password">{t('sync.finary.password')}</Label>
                <div className="relative">
                  <Input
                    id="finary-password"
                    type={showPassword ? 'text' : 'password'}
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    required
                    className="pr-10"
                  />
                  <button
                    type="button"
                    onClick={() => setShowPassword((p) => !p)}
                    aria-label={showPassword ? t('auth.hidePassword') : t('auth.showPassword')}
                    className="absolute top-1/2 right-3 -translate-y-1/2 text-muted-foreground hover:text-foreground"
                  >
                    {showPassword ? <EyeSlash className="size-4" /> : <Eye className="size-4" />}
                  </button>
                </div>
              </div>
              <Button type="submit" disabled={loading || !email || !password} className="w-full" size="sm">
                {loading && <CircleNotch className="size-3.5 animate-spin" />}
                {t('sync.finary.login')}
              </Button>
            </form>
          ) : (
            /* Connected: Sync + TOTP */
            <div className="space-y-3">
              {connectionStatus?.maskedEmail && (
                <p className="text-sm text-muted-foreground text-center">
                  {connectionStatus.maskedEmail}
                </p>
              )}
              <Button onClick={wizard.syncWithTotp} disabled={loading} className="w-full" size="sm">
                {loading ? (
                  <><CircleNotch className="size-3.5 animate-spin" />{t('sync.finary.syncing')}</>
                ) : (
                  <><ArrowsClockwise className="size-3.5" />{t('sync.finary.sync')}</>
                )}
              </Button>

              {totpRequired && (
                <div className="flex gap-2">
                  <div className="flex-1">
                    <Label htmlFor="finary-totp">{t('sync.finary.totp')}</Label>
                    <Input id="finary-totp" value={totpCode} onChange={(e) => wizard.setTotpCode(e.target.value)} placeholder="000000" maxLength={6} className="mt-1" />
                  </div>
                  <Button className="mt-4" onClick={wizard.syncWithTotp} disabled={totpCode.length !== 6 || loading} size="sm">
                    <ArrowRight className="size-3.5" />
                  </Button>
                </div>
              )}
            </div>
          )}

          <FinaryUploadZone variant="modal" onFile={wizard.uploadFile} disabled={loading} />
        </div>
      )}

      {/* Step 2: Account Mapping */}
      {step === 2 && previewData && (
        <FinaryMappingStep
          variant="modal"
          preview={previewData}
          mappings={mappings}
          loading={loading}
          hasSkipAll={wizard.hasSkipAll}
          onBack={wizard.backToStart}
          onImport={wizard.importMapped}
          onActionChange={wizard.setMappingAction}
          onTargetChange={(index, id) => wizard.updateMapping(index, { targetAccountId: id })}
          onNewAccountField={wizard.updateNewAccountField}
        />
      )}

      {/* Step 3: Results */}
      {step === 3 && importResult && (
        <FinaryResultStep variant="modal" result={importResult} onDone={onDone} />
      )}
    </>
  )
}
