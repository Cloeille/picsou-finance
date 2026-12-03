import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Check, Copy } from '@phosphor-icons/react'
import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import {
  buildMcpClientSnippet,
  DEFAULT_MCP_TOKEN_PLACEHOLDER,
  MCP_CLIENTS,
  type McpClientId,
} from '@/features/accessKeys/snippets'

interface McpQuickConnectProps {
  endpoint: string
  token?: string
  defaultClient?: McpClientId
  /** Show the one-time secret dialog's quick-connect subtitle tailored to the active client. */
  showTokenStatusHint?: boolean
}

export function McpQuickConnect({
  endpoint,
  token = DEFAULT_MCP_TOKEN_PLACEHOLDER,
  defaultClient = 'claude-code',
  showTokenStatusHint = false,
}: McpQuickConnectProps) {
  const { t } = useTranslation()
  const [client, setClient] = useState<McpClientId>(defaultClient)
  const [copied, setCopied] = useState(false)
  const copyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  useEffect(() => {
    return () => {
      if (copyTimerRef.current) clearTimeout(copyTimerRef.current)
    }
  }, [])

  const currentClient = useMemo(
    () => MCP_CLIENTS.find((c) => c.id === client) ?? MCP_CLIENTS[0],
    [client],
  )

  const snippet = useMemo(
    () => buildMcpClientSnippet(client, endpoint, token),
    [client, endpoint, token],
  )

  function handleClientChange(next: string) {
    setClient(next as McpClientId)
    setCopied(false)
    if (copyTimerRef.current) {
      clearTimeout(copyTimerRef.current)
      copyTimerRef.current = null
    }
  }

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(snippet)
      setCopied(true)
      if (copyTimerRef.current) clearTimeout(copyTimerRef.current)
      copyTimerRef.current = setTimeout(() => {
        setCopied(false)
        copyTimerRef.current = null
      }, 1500)
    } catch {
      /* clipboard may be unavailable over plain HTTP; the user can select-copy */
    }
  }

  return (
    <div className="space-y-3">
      {showTokenStatusHint && (
        <p className="text-sm text-muted-foreground">
          {currentClient.embedsToken
            ? t('accessKeys.connectQuickHint')
            : t('accessKeys.connectQuickEnvHint')}
        </p>
      )}

      <Tabs value={client} onValueChange={handleClientChange} className="gap-3">
        <TabsList className="w-full" aria-label={t('accessKeys.connectClientLabel')}>
          {MCP_CLIENTS.map((c) => (
            <TabsTrigger key={c.id} value={c.id}>
              {c.label}
            </TabsTrigger>
          ))}
        </TabsList>

        {MCP_CLIENTS.map((c) => {
          const panelLabel =
            c.id === 'claude-desktop' ? t('accessKeys.connectSnippetLabel') : c.label
          const panelSnippet = c.id === client ? snippet : buildMcpClientSnippet(c.id, endpoint, token)

          return (
            <TabsContent key={c.id} value={c.id} className="min-w-0 space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <p className="text-sm font-medium text-muted-foreground">{panelLabel}</p>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="w-full shrink-0 sm:w-auto sm:min-w-32"
                  onClick={handleCopy}
                >
                  {copied ? (
                    <Check className="size-3.5" aria-hidden="true" />
                  ) : (
                    <Copy className="size-3.5" aria-hidden="true" />
                  )}
                  {copied ? t('accessKeys.copied') : t('accessKeys.copy')}
                </Button>
              </div>

              <pre className="min-h-10 overflow-x-auto rounded-xl bg-background p-4 font-mono text-sm leading-relaxed">
                {panelSnippet}
              </pre>

              {c.id === 'codex' && (
                <p className="text-sm text-muted-foreground">{t('accessKeys.connectCodexHint')}</p>
              )}
              {c.id === 'claude-desktop' && (
                <p className="text-sm text-muted-foreground">{t('accessKeys.connectDesktopHint')}</p>
              )}
            </TabsContent>
          )
        })}
      </Tabs>
    </div>
  )
}
