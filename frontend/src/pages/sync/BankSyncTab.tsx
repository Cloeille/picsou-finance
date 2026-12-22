import { useCallback, useEffect, useRef, useState } from 'react'
import { useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useLocation, useNavigate, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { StatusDot } from '@astryxdesign/core/StatusDot'
import { Text } from '@astryxdesign/core/Text'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { SourceDisc } from '@/components/shared/AddAccountSourceList'
import { ChooseAccounts } from '@/components/sync/ChooseAccounts'
import { ConnectorErrorCard } from '@/components/sync/ConnectorDiagnostic'
import { ConnectorWaiting } from '@/components/sync/ConnectorControls'
import { InstitutionSearch } from '@/components/sync/InstitutionSearch'
import { ReportConnectorIssueButton } from '@/components/sync/ReportConnectorIssueButton'
import {
  ArrowsClockwise,
  Trash,
  Bank,
  ArrowSquareOut,
  PiggyBank,
} from '@phosphor-icons/react'
import { extractTypedErrorCode } from '@/lib/connector-report'
import { extractErrorMessage, formatApiError } from '@/lib/errors'
import { isHttpUrl } from '@/lib/utils'
import {
  useBankSyncStatus,
  useCompleteBankSync,
  useDeleteBankConnection,
  useInitiateBankSync,
  useReconnectBankSync,
  useRetryBankSync,
  useWiseStatus,
} from '@/features/sync/hooks'
import { useConnectorError } from '@/features/sync/use-connector-error'
import {
  buildEnableBankingCallbackPath,
  openDesktopEnableBankingAuth,
  shouldUseDesktopEnableBankingWindow,
} from '@/features/desktop/enable-banking'
import { useAppStore } from '@/stores/app-store'
import { useNoAccountsMessageKey } from '@/features/sync/use-no-accounts-message'

type CallbackStatus = 'completing' | 'done' | 'error'

const NO_ACCOUNTS_CODE = 'ENABLE_BANKING_NO_ACCOUNTS'

function redirectToAuthLink(authLink: string) {
  if (!isHttpUrl(authLink)) return
  window.location.href = authLink
}

/** The dot beside a connection's state: red only for what failed, as everywhere in Picsou. */
function statusDotVariant(status: string): 'success' | 'warning' | 'error' | 'neutral' {
  switch (status) {
    case 'LINKED': return 'success'
    case 'EXPIRED': return 'warning'
    case 'FAILED':
    case 'NO_ACCOUNTS': return 'error'
    default: return 'neutral'
  }
}

const WISE_INSTITUTION = /\bwise\b/i

/**
 * Enable Banking only returns Wise Jars when they are selected in its Control Panel, so a Wise
 * connection points members to the Wise Jars connector as an alternative, not a second source
 * for the same Jars, which would count them twice.
 * Only rendered under a Wise row, which keeps the status request off every other member's page.
 */
function WiseJarsHint({ onOpenWiseJars }: { onOpenWiseJars?: () => void }) {
  const { t } = useTranslation()
  const { data: wiseStatus } = useWiseStatus()

  const connected = wiseStatus?.connected && wiseStatus.status === 'CONNECTED'
  const failed = !connected && (wiseStatus?.connected ?? false)
  return (
    <div className="flex items-start gap-2">
      <span aria-hidden className="mt-0.5 flex shrink-0 text-muted-foreground"><Icon icon={PiggyBank} size="sm" /></span>
      <div className="flex min-w-0 flex-col items-start gap-2">
        <Text type="supporting" color="secondary">
          {t(connected ? 'sync.banks.wiseJarsConnected' : failed ? 'sync.banks.wiseJarsFailed' : 'sync.banks.wiseJarsMissing')}
        </Text>
        {!connected && onOpenWiseJars && (
          <Button
            label={t(failed ? 'sync.banks.wiseJarsOpen' : 'sync.banks.wiseJarsConnect')}
            variant="secondary"
            size="sm"
            onClick={onOpenWiseJars}
          />
        )}
      </div>
    </div>
  )
}

interface BankSyncTabProps {
  onOpenWiseJars?: () => void
}

/**
 * The code a bank's return address carries works once, for the member who asked for it. Kept
 * outside the component: a change of profile starts the page over at that same address.
 */
const sentCodes = new WeakMap<QueryClient, string>()

export function BankSyncTab({ onOpenWiseJars }: BankSyncTabProps = {}) {
  const queryClient = useQueryClient()
  const { t } = useTranslation()
  const [searchParams] = useSearchParams()
  const location = useLocation()
  const navigate = useNavigate()
  const desktopMode = useAppStore((s) => s.desktopMode)
  const noAccountsKey = useNoAccountsMessageKey()

  const [deleteId, setDeleteId] = useState<number | null>(null)
  const [callbackStatus, setCallbackStatus] = useState<CallbackStatus | null>(null)
  // The accounts the bank shared on its way back: the add-account flow's last step, which the
  // redirect to the bank's site carried out of the dialog, is held here.
  const [sharedIds, setSharedIds] = useState<ReadonlySet<number> | null>(null)
  const callbackErr = useConnectorError()
  const initiateErr = useConnectorError()
  const retryErr = useConnectorError()
  const [retryingIds, setRetryingIds] = useState<Set<number>>(() => new Set())
  const [authWindowOpen, setAuthWindowOpen] = useState(false)
  const [reconnectingWindowId, setReconnectingWindowId] = useState<number | null>(null)
  const handledCode = useRef(sentCodes.get(queryClient) ?? null)
  /** The code this page finds already sent when it starts over: its address has nothing left to say. */
  const spentCode = useRef(sentCodes.get(queryClient) ?? null)
  const handledError = useRef<string | null>(null)

  const { mutate: completeSync } = useCompleteBankSync()
  const { setError: setCallbackError } = callbackErr

  const cleanBankCallbackUrl = useCallback(() => {
    if (location.pathname.endsWith('/sync/callback')) {
      navigate('/sync?tab=banks', { replace: true })
    } else if (window.location.pathname.endsWith('/sync/callback')) {
      window.history.replaceState(window.history.state, '', '/sync?tab=banks')
    }
  }, [location.pathname, navigate])

  const completeCallback = useCallback((code: string, state: string | null) => {
    completeSync({ code, state }, {
      onSuccess: (accounts) => {
        setSharedIds(new Set(accounts.map((account) => account.id)))
        setCallbackStatus('done')
        setCallbackError(null)
        cleanBankCallbackUrl()
      },
      onError: (err: unknown) => {
        const errorCode = extractTypedErrorCode(err)
        setCallbackStatus('error')
        if (errorCode === NO_ACCOUNTS_CODE) {
          setCallbackError(t(noAccountsKey), errorCode, 'complete')
          cleanBankCallbackUrl()
        } else {
          setCallbackError(extractErrorMessage(err), errorCode, 'complete')
        }
      },
    })
  }, [completeSync, setCallbackError, cleanBankCallbackUrl, t, noAccountsKey])

  useEffect(() => {
    const code = searchParams.get('code')
    if (code && code !== handledCode.current) {
      handledCode.current = code
      sentCodes.set(queryClient, code)
      setCallbackStatus('completing')
      completeCallback(code, searchParams.get('state'))
      return
    }
    if (code && code === spentCode.current) {
      spentCode.current = null
      cleanBankCallbackUrl()
      return
    }
    const oauthError = searchParams.get('error')
    if (!oauthError) {
      handledError.current = null
      return
    }
    if (oauthError !== handledError.current) {
      handledError.current = oauthError
      const detail = searchParams.get('error_description') || oauthError
      setCallbackStatus('error')
      setCallbackError(detail, null, 'complete')
      cleanBankCallbackUrl()
    }
  }, [searchParams, completeCallback, setCallbackError, cleanBankCallbackUrl, queryClient])

  const { data: connections, isLoading: connectionsLoading } = useBankSyncStatus()
  const initiateMutation = useInitiateBankSync()
  const retryMutation = useRetryBankSync()

  async function openAuthLink(
    authLink: string,
    onError: (err: unknown) => void,
    reconnectId?: number,
  ) {
    if (!isHttpUrl(authLink)) {
      onError(new Error(t('sync.banks.initiateError')))
      return
    }
    if (!shouldUseDesktopEnableBankingWindow(desktopMode)) {
      redirectToAuthLink(authLink)
      return
    }
    setAuthWindowOpen(true)
    if (reconnectId !== undefined) setReconnectingWindowId(reconnectId)
    try {
      const outcome = await openDesktopEnableBankingAuth(authLink)
      if (outcome.status === 'callback') {
        navigate(buildEnableBankingCallbackPath(outcome.query), { replace: true })
      }
    } catch (err: unknown) {
      onError(err)
    } finally {
      setAuthWindowOpen(false)
      setReconnectingWindowId(null)
    }
  }

  function handleInitiate(institutionId: string, institutionName: string) {
    initiateMutation.mutate({ institutionId, institutionName }, {
      onSuccess: (data) => {
        initiateErr.setError(null)
        void openAuthLink(data.authLink, (err) => {
          initiateErr.setError(extractErrorMessage(err, t('sync.banks.initiateError')), extractTypedErrorCode(err), 'initiate')
        })
      },
      onError: (err: unknown) => {
        initiateErr.setError(extractErrorMessage(err, t('sync.banks.initiateError')), extractTypedErrorCode(err), 'initiate')
      },
    })
  }

  async function handleRetry(id: number) {
    setRetryingIds((previous) => new Set(previous).add(id))
    try {
      await retryMutation.mutateAsync(id, {
        onSuccess: () => retryErr.setError(null),
        onError: (err: unknown) => {
          const errorCode = extractTypedErrorCode(err)
          const message = errorCode === NO_ACCOUNTS_CODE
            ? t(noAccountsKey)
            : formatApiError(err, t, 'sync.banks.callbackError')
          retryErr.setError(message, errorCode, 'sync')
        },
      })
    } catch {
      // The mutation's onError handler renders the translated failure banner.
    } finally {
      setRetryingIds((previous) => {
        const next = new Set(previous)
        next.delete(id)
        return next
      })
    }
  }

  // Re-initiates the OAuth flow for a dead requisition (failed code exchange,
  // expired PSD2 consent) — a plain retry can never fix those.
  const reconnectMutation = useReconnectBankSync()

  function handleReconnect(id: number) {
    reconnectMutation.mutate(id, {
      onSuccess: (data) => {
        retryErr.setError(null)
        if (data.authLink) {
          void openAuthLink(
            data.authLink,
            (err) => {
              retryErr.setError(formatApiError(err, t, 'sync.banks.initiateError'), extractTypedErrorCode(err), 'initiate')
            },
            id,
          )
        }
      },
      onError: (err: unknown) => {
        retryErr.setError(formatApiError(err, t, 'sync.banks.initiateError'), extractTypedErrorCode(err), 'initiate')
      },
    })
  }

  const deleteMutation = useDeleteBankConnection()

  function handleDelete() {
    if (deleteId !== null) {
      deleteMutation.mutate(deleteId, { onSuccess: () => setDeleteId(null) })
    }
  }

  const connectionToBeDeleted = connections?.find(c => c.id === deleteId)

  const hasConnections = !!connections && connections.length > 0

  return (
    // As wide as the other connectors' sign-in panels.
    <div className="flex max-w-2xl flex-col gap-6">
      {callbackStatus === 'done' && sharedIds && (
        <Card padding={5}>
          <div className="flex flex-col gap-4">
            <Heading level={2}>{t('addAccount.chooseAccounts.title')}</Heading>
            <ChooseAccounts
              ids={sharedIds}
              onDone={() => {
                setCallbackStatus(null)
                navigate('/accounts')
              }}
            />
          </div>
        </Card>
      )}

      {/* Back from the bank: the code is exchanged for the accounts it shared. */}
      {callbackStatus === 'completing' && (
        <Card padding={5}>
          <ConnectorWaiting title={t('sync.banks.callbackCompleting')} />
        </Card>
      )}

      {callbackStatus === 'error' && (
        <ConnectorErrorCard
          message={callbackErr.error
            ? `${t('common.labelColon', { label: t('sync.banks.callbackError') })} ${callbackErr.error}`
            : t('sync.banks.callbackError')}
          code={callbackErr.errorCode}
          step={callbackErr.errorStep}
          connectorId="enable-banking"
          // Trying again starts from the search below: the bank's answer cannot be replayed.
          onRetry={() => {
            setCallbackStatus(null)
            setCallbackError(null)
          }}
        />
      )}

      {initiateErr.error && (
        <ConnectorErrorCard
          message={initiateErr.error}
          code={initiateErr.errorCode}
          step={initiateErr.errorStep}
          connectorId="enable-banking"
          onRetry={() => initiateErr.setError(null)}
        />
      )}

      {retryErr.error && (
        <ConnectorErrorCard
          message={retryErr.error}
          code={retryErr.errorCode}
          step={retryErr.errorStep}
          connectorId="enable-banking"
          onRetry={() => retryErr.setError(null)}
        />
      )}

      {/* The banks already connected come first: what the member has, then how to add more.
          With none, the search stands alone rather than under an empty card. */}
      {(connectionsLoading || hasConnections) && (
        // The title inside its card, as the account groups and the Sync page's categories.
        <Card padding={5} role="region" aria-labelledby="bank-connections-title">
          <div className="flex flex-col gap-4">
            <Heading level={2} id="bank-connections-title">{t('sync.banks.connected')}</Heading>
            {connectionsLoading ? (
              <Text type="supporting" color="secondary">{t('common.loading')}</Text>
            ) : (
              <ul className="flex flex-col divide-y divide-border">
                {connections?.map((conn) => {
                  const isNoAccounts = conn.errorCode === NO_ACCOUNTS_CODE
                  const displayStatus = isNoAccounts ? 'NO_ACCOUNTS' : conn.status
                  const statusLabel = t(`sync.connectionStatus.${displayStatus}`, { defaultValue: displayStatus })
                  const isRetrying = retryingIds.has(conn.id)
                  const isReconnecting =
                    (reconnectMutation.isPending && reconnectMutation.variables === conn.id) ||
                    reconnectingWindowId === conn.id
                  const failed = conn.status === 'FAILED' && !isNoAccounts
                  // An expired consent (PSD2 lasts 180 days) only comes back by signing in again.
                  const expired = conn.status === 'EXPIRED'

                  return (
                    <li key={conn.id} className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0">
                      {/* What follows the head starts under the name, past the disc (2.5rem)
                          and its gap (0.75rem), so a row reads as one block. */}
                      <div className="flex items-center gap-3">
                        <SourceDisc><Bank className="size-5" /></SourceDisc>
                        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                          <Text weight="medium" display="block" maxLines={2}>{conn.institutionName}</Text>
                          {/* The state in words; the dot only repeats it. */}
                          <span className="flex items-center gap-1.5">
                            <span aria-hidden className="flex"><StatusDot variant={statusDotVariant(displayStatus)} label={statusLabel} /></span>
                            <Text type="supporting" color="secondary">{statusLabel}</Text>
                          </span>
                        </div>
                        {/* Removing is not a failure: a quiet button, the dialog asks before. */}
                        <Button
                          label={t('sync.banks.delete')}
                          icon={<Icon icon={Trash} />}
                          isIconOnly
                          variant="ghost"
                          size="sm"
                          tooltip={t('sync.banks.delete')}
                          onClick={() => setDeleteId(conn.id)}
                        />
                      </div>

                      {isNoAccounts && (
                        <div role="alert" className="ps-13">
                          <Text type="supporting" color="secondary">{t(noAccountsKey)}</Text>
                        </div>
                      )}

                      {/* Named buttons rather than bare icons: a phone shows no tooltip, and
                          retrying, signing in again and reporting are not one gesture. A bank that
                          shared no account, or whose consent ran out, cannot be retried, only
                          signed in to again; an expiry is no fault to report. */}
                      {(isNoAccounts || failed || expired) && (
                        <div className="flex flex-wrap gap-2 ps-13">
                          {failed && (
                            <Button
                              label={t('sync.banks.retry')}
                              icon={<Icon icon={ArrowsClockwise} />}
                              variant="secondary"
                              size="sm"
                              isLoading={isRetrying}
                              isDisabled={isReconnecting}
                              onClick={() => void handleRetry(conn.id)}
                            />
                          )}
                          <Button
                            label={t('sync.banks.reconnect')}
                            icon={<Icon icon={ArrowSquareOut} />}
                            variant="secondary"
                            size="sm"
                            isLoading={isReconnecting}
                            isDisabled={isRetrying}
                            onClick={() => handleReconnect(conn.id)}
                          />
                          {!expired && (
                            <ReportConnectorIssueButton
                              connectorId="enable-banking"
                              errorCode={isNoAccounts ? NO_ACCOUNTS_CODE : 'SYNC_FAILED'}
                            />
                          )}
                        </div>
                      )}

                      {WISE_INSTITUTION.test(conn.institutionName) && (
                        <div className="ps-13"><WiseJarsHint onOpenWiseJars={onOpenWiseJars} /></div>
                      )}
                    </li>
                  )
                })}
              </ul>
            )}
          </div>
        </Card>
      )}

      <Card padding={5} role="region" aria-labelledby="bank-add-title">
        <div className="flex flex-col gap-4">
          <div className="flex flex-col gap-1">
            <Heading level={2} id="bank-add-title">{t('sync.banks.add')}</Heading>
            {/* What the connection brings, read before choosing a bank rather than after. */}
            <Text type="supporting" color="secondary">{t('sync.banks.psd2ScopeNote')}</Text>
          </div>
          <InstitutionSearch
            layout="page"
            onConnect={handleInitiate}
            connecting={initiateMutation.isPending || authWindowOpen}
          />
        </div>
      </Card>

      {/* Delete confirmation */}
      <ConfirmDialog
        open={deleteId !== null}
        onOpenChange={(open) => !open && setDeleteId(null)}
        title={t('sync.banks.delete')}
        description={connectionToBeDeleted ? t('sync.banks.deleteConfirm') : ''}
        confirmLabel={t('sync.banks.delete')}
        variant="destructive"
        onConfirm={handleDelete}
        loading={deleteMutation.isPending}
      />
    </div>
  )
}
