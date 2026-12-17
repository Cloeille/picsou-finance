import { useEffect, useMemo, useState, type ComponentType } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Step, Stepper } from '@astryxdesign/core/Stepper'
import { TextInput } from '@astryxdesign/core/TextInput'
import { MagnifyingGlass } from '@phosphor-icons/react'
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogDescription } from '@/components/ui/dialog'
import {
  BackButton,
  BankWizard,
  ExchangeWizard,
  FinaryWizard,
  RevolutWizard,
  TradeRepublicWizard,
  WalletWizard,
  type PickedInstitution,
} from '@/components/shared/AddAccountWizards'
import { AddAccountSourceList } from '@/components/shared/AddAccountSourceList'
import { AccountForm } from '@/components/shared/AccountForm'
import { formatApiError } from '@/lib/errors'
import { AddPropertyModal } from '@/components/property/AddPropertyModal'
import { ChooseAccounts } from '@/components/sync/ChooseAccounts'
import { BourseDirectPanel } from '@/components/sync/BourseDirectPanel'
import { BoursoPanel } from '@/components/sync/BoursoPanel'
import { CaisseEpargnePanel } from '@/components/sync/CaisseEpargnePanel'
import { BanquePopulairePanel } from '@/components/sync/BanquePopulairePanel'
import { LbpPanel } from '@/components/sync/LbpPanel'
import { BnpPanel } from '@/components/sync/BnpPanel'
import { DegiroPanel } from '@/components/sync/DegiroPanel'
import { AmundiPanel } from '@/components/sync/AmundiPanel'
import { NatixisPanel } from '@/components/sync/NatixisPanel'
import { FortuneoPanel } from '@/components/sync/FortuneoPanel'
import { AmexPanel } from '@/components/sync/AmexPanel'
import { CorumPanel } from '@/components/sync/CorumPanel'
import { SofidyPanel } from '@/components/sync/SofidyPanel'
import { PremiereBriquePanel } from '@/components/sync/PremiereBriquePanel'
import { LouvePanel } from '@/components/sync/LouvePanel'
import { IbkrPanel } from '@/components/sync/IbkrPanel'
import { SimplefinPanel } from '@/components/sync/SimplefinPanel'
import { WisePanel } from '@/components/sync/WisePanel'
import { YomoniPanel } from '@/components/sync/YomoniPanel'
import { useAllAccounts, useCreateAccount, useUpdateDebtMetadata } from '@/features/accounts/hooks'
import { ADD_ACCOUNT_SOURCES, type AddAccountSourceKey } from '@/features/sync/connector-catalog'
import type { Account, AccountRequest, AccountType } from '@/types/api'

interface AddAccountModalProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Skip the source picker and open the manual form with this type preselected. */
  defaultType?: AccountType
  /** Called with the created account, so the caller can land on its detail page. */
  onCreated?: (account: Account) => void
}

/** Where the dialog is: the source list, one source's connection, then the accounts it added. */
type ModalStep = 'source' | AddAccountSourceKey | 'accounts'

// Steps that are nothing but a sync Panel behind a Back button.
const PANEL_STEPS: Partial<Record<AddAccountSourceKey, ComponentType<{ onConnected?: () => void }>>> = {
  bourso: BoursoPanel,
  caisseEpargne: CaisseEpargnePanel,
  banquePopulaire: BanquePopulairePanel,
  lbp: LbpPanel,
  bnp: BnpPanel,
  bourseDirect: BourseDirectPanel,
  degiro: DegiroPanel,
  ibkr: IbkrPanel,
  simplefin: SimplefinPanel,
  wise: WisePanel,
  yomoni: YomoniPanel,
  amundi: AmundiPanel,
  natixis: NatixisPanel,
  fortuneo: FortuneoPanel,
  amex: AmexPanel,
  corum: CorumPanel,
  sofidy: SofidyPanel,
  premiereBrique: PremiereBriquePanel,
  louve: LouvePanel,
}

const SOURCE_LABEL = new Map(ADD_ACCOUNT_SOURCES.map((source) => [source.key, source.labelKey]))

/**
 * How long the last step looks for the accounts a connection brought, and how often. Most
 * connectors report success once their first sync has stored the accounts; Trade Republic and
 * Revolut can still be importing when they do, so the list is asked again for a while.
 */
const ACCOUNTS_WAIT_MS = 20_000
const ACCOUNTS_POLL_MS = 2_000

/** Picking a bank in the European search is still finding the institution, so step one. */
function stepIndex(step: ModalStep, institution: PickedInstitution | null): number {
  if (step === 'source' || (step === 'banks' && institution === null)) return 0
  return step === 'accounts' ? 2 : 1
}

/**
 * "Add account": find where the money is, connect it, then choose which of the accounts it
 * brought to show. Three steps a newcomer can follow without knowing what a connector is; the
 * ways that are not a connection (a property, an account kept by hand, an import from another
 * app) open their own forms from the first.
 *
 * The shell stays a Radix dialog while the connector panels inside it open Radix selects,
 * tooltips and confirmations: Astryx's dialog is a modal `<dialog>`, which makes the page outside
 * it inert, and those layers render in the page.
 */
export function AddAccountModal({ open, onOpenChange, defaultType, onCreated }: AddAccountModalProps) {
  const { t } = useTranslation()
  const createAccount = useCreateAccount()
  const updateDebt = useUpdateDebtMetadata()
  const [step, setStep] = useState<ModalStep>('source')
  const [query, setQuery] = useState('')
  const [showManualForm, setShowManualForm] = useState(false)
  const [manualError, setManualError] = useState<string | null>(null)
  const [showPropertyForm, setShowPropertyForm] = useState(false)
  const manualDefaults = useMemo(
    () => (defaultType ? { type: defaultType } : undefined),
    [defaultType],
  )

  // The caller opens the dialog through `open`, which Radix never reports back through
  // onOpenChange: every opening starts from the source list, whatever step the last one closed on.
  const [wasOpen, setWasOpen] = useState(open)
  if (open !== wasOpen) {
    setWasOpen(open)
    if (open) {
      setStep('source')
      setQuery('')
    }
  }

  // "Create a loan" from the Receivables tab skips the source picker: the manual form is
  // the only route, and it is open as soon as the caller supplies the type.
  const manualOpen = showManualForm || (open && Boolean(defaultType))

  async function handleManualSubmit(data: {
    name: string
    type: AccountType
    provider?: string
    currency: string
    currentBalance?: number
    isManual: boolean
    color: string
    ticker?: string
    institutionId?: string
    borrowedAmount?: number
    interestRatePct?: number
    monthlyPayment?: number
    insuranceMonthly?: number
    fileFees?: number
    startDate?: string
    endDate?: string
    openedAt?: string
  }) {
    const request: AccountRequest = {
      name: data.name,
      type: data.type,
      provider: data.provider || undefined,
      currency: data.currency,
      currentBalance: data.currentBalance,
      isManual: true,
      color: data.color,
      ticker: data.ticker || undefined,
      // Set only when a bank was picked from the catalog; the backend resolves its logo from it.
      institutionId: data.institutionId,
      openedAt: data.openedAt || undefined,
    }
    setManualError(null)
    let created
    try {
      created = await createAccount.mutateAsync(request)
    } catch (err) {
      // Said in the form, which stays open with what was typed, so the member can retry.
      setManualError(formatApiError(err, t))
      return
    }

    if (data.type === 'LOAN' && data.borrowedAmount && data.borrowedAmount > 0) {
      try {
        await updateDebt.mutateAsync({
          id: created.id,
          data: {
            borrowedAmount: data.borrowedAmount,
            interestRate: data.interestRatePct != null ? data.interestRatePct / 100 : undefined,
            monthlyPayment: data.monthlyPayment,
            insuranceMonthly: data.insuranceMonthly,
            fileFees: data.fileFees,
            lenderName: data.provider,
            startDate: data.startDate || undefined,
            endDate: data.endDate || undefined,
          },
        })
      } catch {
        // The account exists by now: saving again from the form would create a second one. It
        // closes, and the loan's page is where its terms can be entered again.
        toast.error(t('addAccount.loanTermsFailed'))
      }
    }

    setShowManualForm(false)
    if (defaultType) onOpenChange(false)
    onCreated?.(created)
  }


  return (
    <>
      <Dialog open={open && !defaultType} onOpenChange={onOpenChange}>
        {/* sm:max-w-xl, not just max-w-xl: DialogContent's own `sm:max-w-sm` is a different
            Tailwind variant, so tailwind-merge keeps it and an unprefixed max-w-xl silently has
            no effect above 640px. One height for every step: a dialog sized to each would move
            its title and its steps up and down the screen as the member goes through them. */}
        <DialogContent
          className="flex h-[min(640px,calc(100dvh-2rem))] max-w-xl flex-col gap-5 overflow-hidden sm:max-w-xl"
          // The search takes focus where a keyboard is at hand. On a touch screen that focus
          // opens the on-screen keyboard over half the list before the member has read it, so
          // there the dialog itself takes focus and the keyboard waits for a tap on the search.
          onOpenAutoFocus={(event) => {
            if (!window.matchMedia('(pointer: coarse)').matches) return
            event.preventDefault()
            ;(event.currentTarget as HTMLElement | null)?.focus()
          }}
        >
          <AddAccountSteps
            step={step}
            onStep={setStep}
            query={query}
            onQuery={setQuery}
            onClose={() => onOpenChange(false)}
            onManual={() => {
              onOpenChange(false)
              setShowManualForm(true)
            }}
            onProperty={() => {
              // Its own guided flow rather than a step here: it creates the account, saves the
              // description and runs the first estimate in one pass.
              onOpenChange(false)
              setShowPropertyForm(true)
            }}
          />
        </DialogContent>
      </Dialog>

      {showPropertyForm && (
        <AddPropertyModal open onOpenChange={setShowPropertyForm} />
      )}

      <AccountForm
        open={manualOpen}
        onOpenChange={(next) => {
          setShowManualForm(next)
          setManualError(null)
          if (!next && defaultType) onOpenChange(false)
        }}
        onSubmit={handleManualSubmit}
        defaultValues={manualDefaults}
        loading={createAccount.isPending || updateDebt.isPending}
        error={manualError}
      />
    </>
  )
}

interface AddAccountStepsProps {
  step: ModalStep
  onStep: (step: ModalStep) => void
  query: string
  onQuery: (query: string) => void
  onClose: () => void
  onManual: () => void
  onProperty: () => void
}

/**
 * What the dialog shows, mounted only while it is open: the account list it reads, to tell the
 * accounts a connection brought from those already there, is fetched for an open dialog only.
 */
function AddAccountSteps({ step, onStep, query, onQuery, onClose, onManual, onProperty }: AddAccountStepsProps) {
  const { t } = useTranslation()
  const { data: accounts } = useAllAccounts()
  // The accounts there when the member picked a source: whatever is new afterwards, the
  // connection brought. Null when the list had not loaded, and nothing can be told apart.
  const [known, setKnown] = useState<ReadonlySet<number> | null>(null)
  // The bank search opens with the member's query only from the row that offers it.
  const [bankQuery, setBankQuery] = useState('')
  const [institution, setInstitution] = useState<PickedInstitution | null>(null)

  function open(next: AddAccountSourceKey, searchFor = '') {
    if (next === 'manual') return onManual()
    if (next === 'property') return onProperty()
    setKnown(accounts ? new Set(accounts.map((account) => account.id)) : null)
    setBankQuery(searchFor)
    setInstitution(null)
    onStep(next)
  }

  const back = () => onStep('source')
  const connected = () => onStep('accounts')
  const Panel = step !== 'source' && step !== 'accounts' ? PANEL_STEPS[step] : undefined
  const title =
    step === 'source'
      ? t('addAccount.title')
      : step === 'accounts'
        ? t('addAccount.chooseAccounts.title')
        : t(SOURCE_LABEL.get(step) ?? 'addAccount.title')

  return (
    <>
      <DialogHeader className="shrink-0">
        <DialogTitle>{title}</DialogTitle>
        <DialogDescription />
      </DialogHeader>

      {/* Finary's import counts its own three steps; a second row of steps over it would not
          say which to follow. */}
      {step !== 'finary' && (
        // gap-2: on a phone the steps fold into bars over the current step's name, which Astryx
        // sets flush against them; the gap only exists in that folded layout.
        <Stepper activeStep={stepIndex(step, institution)} label={t('addAccount.stepsLabel')} density="compact" className="shrink-0 gap-2">
          <Step step={0} label={t('addAccount.steps.source')} />
          <Step step={1} label={t('addAccount.steps.connect')} />
          <Step step={2} label={t('addAccount.steps.accounts')} />
        </Stepper>
      )}

      {step === 'source' ? (
        <div className="flex min-h-0 flex-1 flex-col gap-4">
          <TextInput
            type="search"
            label={t('addAccount.searchPlaceholder')}
            isLabelHidden
            placeholder={t('addAccount.searchPlaceholder')}
            startIcon={MagnifyingGlass}
            value={query}
            onChange={onQuery}
            hasClear
          />
          {/* The list scrolls under the search, which stays in reach. */}
          <div className="-mx-1 min-h-0 flex-1 overflow-y-auto px-1">
            <AddAccountSourceList
              query={query}
              onPick={(key) => open(key)}
              onSearchBanks={() => open('banks', query.trim())}
            />
          </div>
        </div>
      ) : (
        <div className="-mx-1 flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-1">
          {step === 'accounts' && <AddedAccounts known={known} onDone={onClose} />}
          {step === 'banks' && (
            <BankWizard
              initialQuery={bankQuery}
              institution={institution}
              onInstitution={setInstitution}
              onDone={onClose}
              onBack={back}
            />
          )}
          {step === 'exchanges' && <ExchangeWizard onDone={connected} onBack={back} />}
          {step === 'wallets' && <WalletWizard onDone={connected} onBack={back} />}
          {step === 'tr' && <TradeRepublicWizard onDone={connected} onBack={back} />}
          {step === 'revolut' && <RevolutWizard onDone={connected} onBack={back} />}
          {/* An import ends on its own summary of what it brought. */}
          {step === 'finary' && <FinaryWizard onDone={onClose} onBack={back} />}
          {Panel && (
            <>
              <BackButton onClick={back} />
              <Panel onConnected={connected} />
            </>
          )}
        </div>
      )}
    </>
  )
}

/**
 * The accounts that appeared since the member picked a source. A connector that reports success
 * before its import has stored everything gets ACCOUNTS_WAIT_MS to show them; past that, the
 * step says there is nothing new rather than wait on.
 */
function AddedAccounts({ known, onDone }: { known: ReadonlySet<number> | null; onDone: () => void }) {
  const [waited, setWaited] = useState(false)
  useEffect(() => {
    const id = setTimeout(() => setWaited(true), ACCOUNTS_WAIT_MS)
    return () => clearTimeout(id)
  }, [])

  // Without the list from before, nothing can be called new: the step says so at once.
  const [looking, setLooking] = useState(known !== null)
  const { data: accounts, refetch } = useAllAccounts({ refetchInterval: looking ? ACCOUNTS_POLL_MS : false })
  const added = useMemo(
    () => new Set(known && accounts ? accounts.filter((account) => !known.has(account.id)).map((a) => a.id) : []),
    [known, accounts],
  )
  if (looking && (added.size > 0 || waited)) setLooking(false)

  // A panel reports success from its own status, which refreshes no account list: ask now.
  useEffect(() => {
    void refetch()
  }, [refetch])

  return <ChooseAccounts ids={looking ? null : added} onDone={onDone} />
}
