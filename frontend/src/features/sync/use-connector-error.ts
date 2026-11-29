import { useCallback, useState } from 'react'
import type { ConnectorReportStep } from '@/lib/connector-report'

interface ConnectorErrorState {
  message: string | null
  code: string | null
  step: ConnectorReportStep | null
  reportable: boolean
}

const EMPTY: ConnectorErrorState = { message: null, code: null, step: null, reportable: false }

/** Tracks a connector error message, its typed code, failing step, and whether it originated from the connector. */
export function useConnectorError() {
  const [state, setState] = useState<ConnectorErrorState>(EMPTY)
  const setError = useCallback(
    (message: string | null, code?: string | null, step?: ConnectorReportStep | null) => {
      setState(message ? { message, code: code ?? null, step: step ?? null, reportable: true } : EMPTY)
    },
    [],
  )
  const setLocalError = useCallback((message: string) => {
    setState({ message, code: null, step: null, reportable: false })
  }, [])
  return {
    error: state.message,
    errorCode: state.code,
    errorStep: state.step,
    reportable: state.reportable,
    setError,
    setLocalError,
  }
}
