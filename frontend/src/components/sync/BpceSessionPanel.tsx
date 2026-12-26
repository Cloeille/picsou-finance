import { useCallback, useEffect, useRef, useState } from "react"
import { Bank, DeviceMobile, Plus, SignOut } from '@phosphor-icons/react'
import { useTranslation } from "react-i18next"
import { Badge } from "@astryxdesign/core/Badge"
import { Button } from "@astryxdesign/core/Button"
import { Icon } from "@astryxdesign/core/Icon"
import { Selector } from "@astryxdesign/core/Selector"
import { Text } from "@astryxdesign/core/Text"
import { Token } from "@astryxdesign/core/Token"
import {
  ConnectorField, ConnectorNote, ConnectorSection, ConnectorSessionActions, ConnectorStatus, ConnectorSubmit,
  ConnectorWaiting,
} from "./ConnectorControls"
import { ConnectorKeypad } from "./ConnectorKeypad"
import { ConfirmDialog } from "@/components/shared/ConfirmDialog"
import { ConnectorErrorCard } from "./ConnectorDiagnostic"
import {
  useBpceClearSession,
  useBpceSessions,
  useProviderClear,
  useProviderComplete,
  useProviderStatus,
  useProviderSync,
} from "@/features/sync/hooks"
import { extractTypedErrorCode, SIDECAR_PROVIDER_TO_CONNECTOR_ID } from "@/lib/connector-report"
import { useSidecarErrors, formatCountdown, isLostRequest } from "@/features/sync/sidecar-errors"
import type { BpceAuthInitResponse, CaisseEpargneSessionStatus } from "@/types/api"

/**
 * `KEYPAD` shows the bank's virtual keypad in place of the form: the user reads
 * the pad and clicks their own digits. Picsou never sees the password, only the
 * positions of the clicked keys, held in component state until Validate.
 * `AWAITING_APP` has no form: the bank pushes a Sécur'Pass notification and the
 * completion request stays open until the user approves it on their phone.
 *
 * One attempt only. A wrong password spends a bank attempt and can lock the
 * account, so nothing in this panel replays `initiate` or `keypad` after a
 * failure: after an error the form simply comes back and the user decides.
 */
type AuthState =
  | "IDLE"
  | "SUBMITTING"
  | "KEYPAD"
  | "SENDING_KEYPAD"
  | "AWAITING_APP"
  | "ERROR"

/** The bank's password is 6 to 12 digits; the sidecar enforces the same bounds. */
const MIN_POSITIONS = 6
const MAX_POSITIONS = 12
const DEFAULT_COLUMNS = 5

interface KeypadPad {
  processId: string
  images: string[]
  columns: number
}

/** The sidecar waits this long for the human to approve on the phone (COMPLETE_WAIT_SECONDS). */
const HUMAN_WAIT_SECONDS = 150

/**
 * How long the panel keeps polling the session once the completion request is lost:
 * the backend's own window (170 s, the human wait plus collecting the session) and a margin.
 */
const LOST_COMPLETION_WAIT_MS = 180_000
const LOST_COMPLETION_POLL_MS = 3_000
/**
 * Each poll tick sends its own status read, bounded by this, rather than refetching the
 * status query: a refetch every 3 s would cancel a read slower than that, so a slow network
 * would never see the session; and waiting on one read could hang on a request that never
 * returns. Reads may overlap; the first live answer wins.
 */
const LOST_COMPLETION_READ_TIMEOUT_MS = 10_000

/** Contracts Picsou does not import but can name, by "family/sub-family" code. */
const KNOWN_UNSUPPORTED_CONTRACTS = new Map([
  ["6/12", "sync.bpceContracts.personalLoan"],
  ["6/13", "sync.bpceContracts.homeLoan"],
  ["2/11", "sync.bpceContracts.revolvingCredit"],
])

/** The banks of the BPCE platform: same login, keypad, Sécur'Pass and payloads. */
export type BpceProviderId = "caisseEpargne" | "banquePopulaire"

/**
 * The calls the panel makes itself, outside the mutation cache: `initiateAuth` and
 * `sendKeypad` carry the identifier and the password positions, which must not
 * linger in any cache. `region` is the empty string for a bank without a region step.
 */
export interface BpceLoginApi {
  initiateAuth: (customerId: string, region: string) => Promise<BpceAuthInitResponse>
  sendKeypad: (processId: string, positions: number[]) => Promise<unknown>
  /** One status per connection of the member; `timeoutMs` bounds a read made outside the query cache. */
  listSessions: (timeoutMs?: number) => Promise<CaisseEpargneSessionStatus[]>
  /** No id removes every connection. */
  clearSession: (sessionId?: number) => Promise<unknown>
}

/** One choice of the region step: the code sent to the backend and its display name. */
export interface BpceRegionOption {
  value: string
  label: string
}

export interface BpceSessionPanelProps {
  /** Entry of `sidecarProviders` whose session this panel drives. */
  provider: BpceProviderId
  api: BpceLoginApi
  /** i18n namespace holding the panel's copy, e.g. `sync.caisseEpargne`. */
  translationPrefix: string
  /** Prefix for the control ids and test ids, e.g. `caisse-epargne` -> `caisse-epargne-customer-id`. */
  fieldIdPrefix: string
  /**
   * A bank whose login page first asks which regional bank holds the account
   * (Banque Populaire). The form then shows a required select before the identifier,
   * labelled by `<prefix>.region` with `<prefix>.regionPlaceholder` as its empty choice.
   */
  regions?: readonly BpceRegionOption[]
  /** The bank's identifiers hold letters as well as digits (Banque Populaire). */
  alphanumericIdentifier?: boolean
  onConnected?: () => void
}

export function BpceSessionPanel({
  provider,
  api,
  translationPrefix,
  fieldIdPrefix,
  regions,
  alphanumericIdentifier = false,
  onConnected,
}: BpceSessionPanelProps) {
  const { t } = useTranslation()
  const key = useCallback((suffix: string) => `${translationPrefix}.${suffix}`, [translationPrefix])
  const [authState, setAuthState] = useState<AuthState>("IDLE")
  const [customerId, setCustomerId] = useState("")
  // Caisse d'Epargne and Banque Populaire: the backend remembers the identifier of the last
  // successful login (encrypted, never sent back) and an empty one reuses it. This flag shows
  // the field to type another one.
  const [typingIdentifier, setTypingIdentifier] = useState(false)
  const [region, setRegion] = useState("")
  const [pad, setPad] = useState<KeypadPad | null>(null)
  // Key positions only (indexes in the pad's DOM order), never digits. Component
  // state only: no query, no mutation cache, no storage, no log.
  const [positions, setPositions] = useState<number[]>([])
  const [keypadSecondsLeft, setKeypadSecondsLeft] = useState(0)
  const [secondsLeft, setSecondsLeft] = useState(0)
  // Shows the login form while a connection already exists, to add another one.
  const [adding, setAdding] = useState(false)
  // The connection whose disconnect waits for confirmation.
  const [removingId, setRemovingId] = useState<number | null>(null)
  const [confirmingDisconnect, setConfirmingDisconnect] = useState(false)
  // When the completion request was lost: the waiting card stays and the session is polled.
  const [lostCompletionAt, setLostCompletionAt] = useState<number | null>(null)
  // The ids of the connections stored when the attempt started, null before the first attempt. A
  // login only starts once the list was read, and the set is never rebuilt from a later read. A
  // login always stores a new row (a replaced connection is deleted first, ids are never reused),
  // so a row outside this set is this attempt's, whatever the other connections are.
  const [knownConnectionIds, setKnownConnectionIds] = useState<ReadonlySet<number> | null>(null)
  // Bumped each time the notification is armed (the first sync was queued, or a failed removal
  // re-arms it), so the effect below runs again even though nothing else changed: the new
  // connection may already be listed as synced when the queueing answers.
  const [notifyRearmed, setNotifyRearmed] = useState(0)
  // Synchronous guard: state updates are async, so a fast double click could
  // otherwise reach the bank twice.
  // Set by the first press of Connect: the region list then says when nothing is picked.
  const [regionAttempted, setRegionAttempted] = useState(false)
  const submitting = useRef(false)
  // Set once the login completed and its first sync was queued: the caller is told
  // "connected" only when that sync succeeded, so the accounts exist by then.
  const notifyConnectedOnSuccess = useRef(false)
  const firstSyncStarted = useRef(false)
  const authAttempt = useRef(0)

  const status = useProviderStatus(provider)
  const complete = useProviderComplete(provider)
  const sync = useProviderSync(provider)
  const logout = useProviderClear(provider)
  const { mutate: completeMutate } = complete
  const { mutate: syncMutate } = sync
  const { refetch: refetchStatus } = status

  const {
    error, setError, formatSyncError, formatError, messageForCode,
    statusError, visibleError, visibleErrorCode, canReportError,
  } = useSidecarErrors(translationPrefix, status)

  const startFirstSync = useCallback(() => {
    if (firstSyncStarted.current) return
    firstSyncStarted.current = true
    setLostCompletionAt(null)
    setAuthState("IDLE")
    setCustomerId("")
    setTypingIdentifier(false)
    setAdding(false)
    void refetchStatus()
    // A fresh session holds no accounts yet. Both completion paths queue one
    // first sync, and the caller is told only once its accounts exist.
    syncMutate(undefined, {
      onSuccess: () => {
        notifyConnectedOnSuccess.current = true
        setNotifyRearmed((count) => count + 1)
      },
      onError: (value) => setError(formatSyncError(value), extractTypedErrorCode(value)),
    })
  }, [formatSyncError, refetchStatus, setError, syncMutate])

  useEffect(() => {
    if (lostCompletionAt === null) return
    let cancelled = false
    const attempt = authAttempt.current
    const timer = setInterval(() => {
      if (Date.now() - lostCompletionAt >= LOST_COMPLETION_WAIT_MS) {
        clearInterval(timer)
        // Stop sending reads, but let a recent in-flight read confirm the login.
        // Keep its effect alive until success, a new attempt or unmount.
        setError(t(key("errors.appValidationTimeout")), "APP_VALIDATION_TIMEOUT")
        setAuthState("ERROR")
        return
      }
      const readStartedAt = Date.now()
      // A connection that was already active makes the aggregate status active before this
      // login is stored: only a connection this attempt did not start with confirms it.
      void api
        .listSessions(LOST_COMPLETION_READ_TIMEOUT_MS)
        .then((rows) => {
          if (cancelled || attempt !== authAttempt.current) return
          if (Date.now() - readStartedAt >= LOST_COMPLETION_READ_TIMEOUT_MS) return
          if (!knownConnectionIds || !Array.isArray(rows)) return
          if (!rows.some((row) => row.id != null && !knownConnectionIds.has(row.id))) return
          cancelled = true
          clearInterval(timer)
          setError(null)
          startFirstSync()
        })
        .catch(() => {
          // Only status reads are retried. Authentication is never replayed.
        })
    }, LOST_COMPLETION_POLL_MS)
    return () => {
      cancelled = true
      clearInterval(timer)
    }
  }, [api, key, knownConnectionIds, lostCompletionAt, setError, startFirstSync, t])

  const connected = status.data?.isActive === true
  if (confirmingDisconnect && !connected && !logout.isPending) {
    setConfirmingDisconnect(false)
  }
  const useRememberedIdentifier = status.data?.remembered === true && !typingIdentifier && !adding
  const syncStatus = status.data?.syncStatus ?? "IDLE"
  const isSyncing = syncStatus === "QUEUED" || syncStatus === "RUNNING"
  // A connection only turns inactive through a failed sync, so a member with none active but
  // some left still has a sync state: they stay listed and can be removed.
  const sessionsEnabled = connected || syncStatus !== "IDLE"
  const sessions = useBpceSessions(provider, api.listSessions, status.dataUpdatedAt, sessionsEnabled)
  const disconnectOne = useBpceClearSession(provider, api.clearSession)
  const requestingSync = sync.isPending || isSyncing
  // Every row carries its session id (a database id, never reused, non-sensitive) next to the hint:
  // two connections can share the last characters of their identifier, and a row may have none.
  // The reference never depends on the other rows, so no row is renamed when another is removed.
  const connectionRows = Array.isArray(sessions.data) ? sessions.data : []
  const labelOf = (row: CaisseEpargneSessionStatus) => {
    const hint = row.identifierHint ?? ""
    return hint === ""
      ? t(key("connectionLabelNoHint"), { n: row.id })
      : t(key("connectionLabelNumbered"), { hint, n: row.id })
  }
  const removingRow = connectionRows.find((row) => row.id === removingId)
  const removingLabel = removingRow === undefined ? "" : labelOf(removingRow)
  // The top-level action removes every connection, and says so once there are several.
  const severalConnections = connectionRows.length > 1
  const unsupportedCount = status.data?.unsupported.length ?? 0
  // A login is told apart from the connections that were already there by the list read before it
  // started. Without that read (status or list pending or failed) nothing may be sent to the bank.
  // The rows shown may predate the latest status read (a login or a removal since): only a list
  // read after it is a baseline.
  const connectionsRead = sessions.isCurrent
  const baselineMissing = status.data === undefined || (sessionsEnabled && !connectionsRead)
  // Independent of the aggregate error: a FAILED status read fine next to a failed list read has
  // no retry of its own, and the sign-in stays closed until the list is read.
  const connectionsError =
    sessionsEnabled && !connectionsRead && sessions.isError ? formatError(sessions.error) : null

  // The aggregate is another connection's state too: it stays FAILED while one is failed and is
  // SUCCESS when only a sibling synced. Once an attempt has its baseline, only the row it stored
  // (an id outside the baseline) can tell that its own first sync succeeded.
  const attemptSynced =
    knownConnectionIds === null
      ? syncStatus === "SUCCESS"
      : (Array.isArray(sessions.data) ? sessions.data : []).some(
          (row) => row.id != null && !knownConnectionIds.has(row.id) && row.syncStatus === "SUCCESS",
        )
  useEffect(() => {
    if (!attemptSynced || !notifyConnectedOnSuccess.current) return
    notifyConnectedOnSuccess.current = false
    onConnected?.()
  }, [attemptSynced, notifyRearmed, onConnected])

  useEffect(() => {
    if (authState !== "AWAITING_APP") return
    const timer = setInterval(() => setSecondsLeft((value) => Math.max(0, value - 1)), 1_000)
    return () => clearInterval(timer)
  }, [authState])

  // The pad is stable for a short time only: once it is out of date nothing may
  // be sent, so the keypad goes away and everything the user clicked is dropped.
  useEffect(() => {
    if (authState !== "KEYPAD") return
    const timer = setInterval(() => setKeypadSecondsLeft((value) => Math.max(0, value - 1)), 1_000)
    return () => clearInterval(timer)
  }, [authState])

  const expired = authState === "KEYPAD" && keypadSecondsLeft <= 0
  if (expired) {
    // Derived during render (React's "adjust state on change" pattern), not in an effect.
    setPad(null)
    setPositions([])
    setKeypadSecondsLeft(0)
    setError(t(key("errors.keypadExpired")), "KEYPAD_EXPIRED")
    setAuthState("ERROR")
  }

  const resetKeypad = () => {
    setPad(null)
    setPositions([])
    setKeypadSecondsLeft(0)
  }

  const cancelKeypad = () => {
    if (authState !== "KEYPAD") return
    resetKeypad()
    setError(null)
    setAuthState("IDLE")
  }

  const awaitSecurPass = (processId: string) => {
    // One completion call: only session status may be polled if its answer is lost.
    completeMutate(
      { processId },
      {
        onSuccess: startFirstSync,
        onError: (value) => {
          if (isLostRequest(value)) {
            // Keep the waiting card: the session status tells whether it went through.
            // Recovery gets a full window even if the approval countdown already elapsed.
            setSecondsLeft(LOST_COMPLETION_WAIT_MS / 1_000)
            setLostCompletionAt(Date.now())
            return
          }
          setError(formatError(value), extractTypedErrorCode(value))
          setAuthState("ERROR")
        },
      }
    )
  }

  const submit = async () => {
    if (submitting.current || baselineMissing) return
    submitting.current = true
    authAttempt.current += 1
    firstSyncStarted.current = false
    setLostCompletionAt(null)
    setKnownConnectionIds(
      new Set((sessions.data ?? []).flatMap((row) => (row.id == null ? [] : [row.id]))),
    )
    setError(null)
    setAuthState("SUBMITTING")
    try {
      const result = await api.initiateAuth(useRememberedIdentifier ? "" : customerId, region)
      const images = result.keypad?.images
      if (!result.processId || !Array.isArray(images) || images.length !== 10) {
        setError(t(key("errors.formatChanged")), "UPSTREAM_FORMAT_CHANGED")
        setAuthState("ERROR")
        return
      }
      const columns = Number(result.keypad.columns)
      setPad({
        processId: result.processId,
        images,
        columns: Number.isInteger(columns) && columns >= 1 && columns <= 10 ? columns : DEFAULT_COLUMNS,
      })
      setPositions([])
      setKeypadSecondsLeft(Math.max(0, Math.floor(result.expiresInSeconds ?? 0)))
      setAuthState("KEYPAD")
    } catch (value) {
      setError(formatError(value), extractTypedErrorCode(value))
      setAuthState("ERROR")
      // A rejected remembered identifier is forgotten server side: re-read the
      // status so the field comes back.
      if (useRememberedIdentifier) void refetchStatus()
    } finally {
      submitting.current = false
    }
  }

  const pressKey = (index: number) => {
    if (authState !== "KEYPAD") return
    setPositions((current) => (current.length >= MAX_POSITIONS ? current : [...current, index]))
  }

  const validateKeypad = async () => {
    if (!pad || authState !== "KEYPAD" || submitting.current) return
    if (positions.length < MIN_POSITIONS || positions.length > MAX_POSITIONS) return
    submitting.current = true
    const { processId } = pad
    const sent = positions
    setAuthState("SENDING_KEYPAD")
    // The request owns the only copy from here on: nothing of it stays in state.
    resetKeypad()
    try {
      await api.sendKeypad(processId, sent)
      // The keypad TTL is over: the user now only has the sidecar's 150 s human
      // wait to approve, so that is what the countdown shows.
      setSecondsLeft(HUMAN_WAIT_SECONDS)
      setAuthState("AWAITING_APP")
      awaitSecurPass(processId)
    } catch (value) {
      setError(formatError(value), extractTypedErrorCode(value))
      setAuthState("ERROR")
    } finally {
      submitting.current = false
    }
  }

  if (status.isLoading) return <Text type="supporting" color="secondary">{t("common.loading")}</Text>

  const keypadUp = authState === "KEYPAD" && pad !== null
  const showForm = (!connected || adding) && authState !== "AWAITING_APP" && !keypadUp
  const pending =
    authState === "SUBMITTING" || authState === "KEYPAD" || authState === "SENDING_KEYPAD"
  // With a region step, nothing goes out before both choices are made.
  const incomplete = !useRememberedIdentifier && regions !== undefined && (region === "" || customerId === "")

  return (
    <div className="flex flex-col gap-6">
      <ConnectorStatus connected={connected} activeLabel={t(key("sessionActive"))} scope={t(key("scope"))}>
        {isSyncing && (
          <ConnectorNote>{syncStatus === "QUEUED" ? t(key("queued")) : t(key("syncing"))}</ConnectorNote>
        )}
        {syncStatus === "SUCCESS" && status.data?.lastSyncCompletedAt && (
          <ConnectorNote tone="success">
            {t(key("syncSuccess"))}
            {/* The list it points to is only rendered for a live session. */}
            {connected && unsupportedCount > 0 && (
              <span className="text-muted-foreground">
                {" "}
                {t("sync.bpceContracts.notImported", { count: unsupportedCount })}
              </span>
            )}
          </ConnectorNote>
        )}
      </ConnectorStatus>

      {visibleError && (
        <ConnectorErrorCard
          message={visibleError}
          code={visibleErrorCode}
          connectorId={canReportError ? SIDECAR_PROVIDER_TO_CONNECTOR_ID[provider] : undefined}
          onRetry={statusError && !error ? () => void status.refetch() : undefined}
        />
      )}
      {connectionsError && (
        <ConnectorErrorCard
          message={connectionsError}
          code={extractTypedErrorCode(sessions.error)}
          onRetry={() => void sessions.refetch()}
        />
      )}

      {connected && (
        <>
          <ConnectorSessionActions
            translationPrefix={translationPrefix}
            syncing={requestingSync}
            disconnecting={logout.isPending}
            onSync={() => {
              setError(null)
              sync.mutate(undefined, {
                onError: (value) => setError(formatSyncError(value), extractTypedErrorCode(value)),
              })
            }}
            onDisconnect={() => setConfirmingDisconnect(true)}
            disconnectLabel={severalConnections ? t(key("clearAllSessions")) : undefined}
          >
            {!adding && (
              <Button
                type="button"
                label={t(key("addConnection"))}
                icon={<Icon icon={Plus} />}
                variant="secondary"
                onClick={() => setAdding(true)}
              />
            )}
          </ConnectorSessionActions>

          {unsupportedCount > 0 && (
            <ConnectorSection className="gap-2">
              <Text weight="medium">{t(key("unsupportedTitle"))}</Text>
              <Text type="supporting" color="secondary">{t(key("unsupportedHint"))}</Text>
              {/* Family and sub-family codes only: the contract id is never shown. */}
              <ul className="flex flex-wrap gap-2">
                {status.data?.unsupported.map((contract, index) => {
                  const code = contract.subFamilyCode
                    ? `${contract.familyCode}/${contract.subFamilyCode}`
                    : contract.familyCode
                  const nameKey = KNOWN_UNSUPPORTED_CONTRACTS.get(code)
                  return (
                    <li key={`${contract.familyCode}-${index}`}>
                      <Token label={nameKey ? `${t(nameKey)} (${code})` : code} />
                    </li>
                  )
                })}
              </ul>
            </ConnectorSection>
          )}
        </>
      )}

      {/* Listed even when none is active, so an expired connection can still be removed. */}
      {connectionRows.length > 0 && (
        <ul className="flex flex-col gap-2">
          {connectionRows.map((row) => {
            const label = labelOf(row)
            const rowBadge = !row.isActive
              ? t(key("errors.sessionExpired"))
              : row.syncStatus === "QUEUED"
                ? t(key("queued"))
                : row.syncStatus === "RUNNING"
                  ? t(key("syncing"))
                  : row.syncStatus === "SUCCESS"
                    ? t(key("syncSuccess"))
                    : (messageForCode(row.lastSyncError, "sync") ?? t(key("errors.serverError")))
            return (
              <li key={row.id ?? undefined} className="flex items-center justify-between gap-3">
                <Text type="supporting" className="font-mono">
                  {label}
                </Text>
                {(!row.isActive || row.syncStatus !== "IDLE") && <Badge variant="neutral" label={rowBadge} />}
                <Button
                  type="button"
                  label={t(key("disconnectRow"), { label })}
                  icon={<Icon icon={SignOut} />}
                  isIconOnly
                  variant="ghost"
                  size="sm"
                  isDisabled={disconnectOne.isPending || row.id == null}
                  onClick={() => setRemovingId(row.id ?? null)}
                />
              </li>
            )
          })}
        </ul>
      )}

      {showForm && (
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault()
            if (incomplete || baselineMissing) return
            void submit()
          }}
        >
          {regions && !useRememberedIdentifier && (
            <Selector
              id={`${fieldIdPrefix}-region`}
              label={t(key("region"))}
              placeholder={t(key("regionPlaceholder"))}
              options={regions.map((option) => ({ value: option.value, label: option.label }))}
              value={region || undefined}
              onChange={setRegion}
              status={regionAttempted && region === "" ? { type: "error", message: t("sync.field.chooseOne") } : undefined}
              hasSearch={regions.length > 8}
              searchPlaceholder={t("common.search")}
              presentation="adaptive"
              width="100%"
            />
          )}
          {useRememberedIdentifier ? (
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="flex items-center gap-1.5">
                <Icon icon={Bank} size="sm" color="secondary" />
                <Text>{t(key("rememberedIdentifier"))}</Text>
              </span>
              <Button
                type="button"
                label={t(key("useAnotherIdentifier"))}
                variant="ghost"
                size="sm"
                onClick={() => setTypingIdentifier(true)}
              />
            </div>
          ) : (
            <div className="flex flex-col gap-2">
              <ConnectorField
                id={`${fieldIdPrefix}-customer-id`} kind="text" icon={Bank} label={t(key("customerId"))}
                format={alphanumericIdentifier ? "alphanumeric" : "digits"}
                value={customerId} onChange={setCustomerId}
              />
              {status.data?.remembered === true && !adding && (
                <div className="-ms-2 flex">
                  <Button
                    type="button"
                    label={t(key("backToRememberedIdentifier"))}
                    variant="ghost"
                    size="sm"
                    onClick={() => setTypingIdentifier(false)}
                  />
                </div>
              )}
            </div>
          )}
          <ConnectorSubmit
            busy={pending} label={t(key("connect"))} busyLabel={t(key("connecting"))}
            isDisabled={baselineMissing}
            onPress={() => setRegionAttempted(true)}
          />
        </form>
      )}

      {keypadUp && pad && (
        <ConnectorKeypad
          testIdPrefix={fieldIdPrefix}
          title={t(key("keypad.title"))}
          description={t(key("keypad.description"))}
          columns={pad.columns}
          // Plain <img src> only: the pad comes from the bank, nothing is injected as HTML.
          // Names are ranks ("Key 1"), never digits, so assistive tech cannot leak them.
          keys={pad.images.map((src) => (
            <img src={src} alt="" draggable={false} className="size-full object-contain" />
          ))}
          keyLabel={(index) => t(key("keypad.key"), { n: index + 1 })}
          enteredCount={positions.length}
          enteredLabel={t(key("keypad.entered"), { count: positions.length })}
          countdownLabel={t(key("keypad.countdownLabel"))}
          secondsLeft={keypadSecondsLeft}
          canValidate={positions.length >= MIN_POSITIONS && positions.length <= MAX_POSITIONS}
          onPress={pressKey}
          onClear={() => setPositions([])}
          onCancel={cancelKeypad}
          onValidate={() => void validateKeypad()}
          labels={{
            cancel: t(key("keypad.cancel")),
            clear: t(key("keypad.clear")),
            validate: t(key("keypad.validate")),
          }}
        />
      )}

      {(!connected || adding) && authState === "AWAITING_APP" && (
        <ConnectorWaiting icon={DeviceMobile} title={t(key("securPassPrompt"))} hint={t(key("securPassHint"))}>
          <Text type="supporting" color="secondary">
            {t(key("countdownLabel"))}{" "}
            <span data-testid={`${fieldIdPrefix}-countdown`} className="font-medium tabular-nums">
              {formatCountdown(secondsLeft)}
            </span>
          </Text>
        </ConnectorWaiting>
      )}

      <ConfirmDialog
        open={removingId !== null}
        onOpenChange={(open) => {
          if (!open && !disconnectOne.isPending) setRemovingId(null)
        }}
        title={t(key("disconnectRow"), { label: removingLabel })}
        description={t(key("disconnectRowConfirm"), { label: removingLabel })}
        confirmLabel={t(key("disconnectConfirmAction"))}
        variant="destructive"
        loading={disconnectOne.isPending}
        onConfirm={() => {
          if (removingId === null) return
          // The caller waits for the first sync of the connection this attempt stored. Removing
          // that one cancels the notification, so another connection's success cannot stand in
          // for it; removing any other connection leaves it armed.
          const removingAwaited =
            notifyConnectedOnSuccess.current
            && knownConnectionIds !== null
            && !knownConnectionIds.has(removingId)
          if (removingAwaited) notifyConnectedOnSuccess.current = false
          setError(null)
          disconnectOne.mutate(removingId, {
            onSettled: () => setRemovingId(null),
            onError: (value) => {
              if (removingAwaited) {
                // The awaited connection may have synced while its removal was pending.
                notifyConnectedOnSuccess.current = true
                setNotifyRearmed((count) => count + 1)
              }
              setError(formatError(value), extractTypedErrorCode(value))
            },
          })
        }}
      />
      <ConfirmDialog
        open={confirmingDisconnect}
        onOpenChange={(open) => {
          if (!open && !logout.isPending) setConfirmingDisconnect(false)
        }}
        title={t(key(severalConnections ? "clearAllSessions" : "clearSession"))}
        description={t(key(severalConnections ? "disconnectAllConfirm" : "disconnectConfirm"))}
        confirmLabel={t(key(severalConnections ? "disconnectAllConfirmAction" : "disconnectConfirmAction"))}
        variant="destructive"
        loading={logout.isPending}
        onConfirm={() => {
          setError(null)
          logout.mutate(undefined, {
            onSuccess: () => {
              notifyConnectedOnSuccess.current = false
              setConfirmingDisconnect(false)
              setAuthState("IDLE")
            },
            onError: (value) => {
              setConfirmingDisconnect(false)
              setError(formatError(value), extractTypedErrorCode(value))
            },
          })
        }}
      />
    </div>
  )
}
