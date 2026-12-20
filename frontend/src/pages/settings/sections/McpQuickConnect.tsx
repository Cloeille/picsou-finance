import { useId, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { CodeBlock } from '@astryxdesign/core/CodeBlock'
import { Tab, TabList } from '@astryxdesign/core/TabList'
import { Text } from '@astryxdesign/core/Text'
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
  /** In the one-time key dialog: say whether the command already holds the key or reads it. */
  showTokenStatusHint?: boolean
}

/**
 * The command that adds Picsou to an assistant, one tab per assistant. Only the chosen
 * assistant's command is drawn, so its copy button copies exactly what is on screen.
 */
export function McpQuickConnect({
  endpoint,
  token = DEFAULT_MCP_TOKEN_PLACEHOLDER,
  defaultClient = 'claude-code',
  showTokenStatusHint = false,
}: McpQuickConnectProps) {
  const { t } = useTranslation()
  const [client, setClient] = useState<McpClientId>(defaultClient)
  const panelId = useId()

  const current = MCP_CLIENTS.find((c) => c.id === client) ?? MCP_CLIENTS[0]
  const snippet = useMemo(() => buildMcpClientSnippet(current.id, endpoint, token), [current.id, endpoint, token])

  return (
    <div className="flex min-w-0 flex-col gap-3">
      {/* Five assistants do not fit a phone's width: the strip scrolls, as the other tab strips do. */}
      <TabList
        value={current.id}
        onChange={(next) => setClient(next as McpClientId)}
        role="tablist"
        edge="outsetStart"
        aria-label={t('accessKeys.connectClientLabel')}
      >
        {MCP_CLIENTS.map((c) => (
          <Tab key={c.id} value={c.id} label={c.label} panelId={panelId} />
        ))}
      </TabList>

      <div id={panelId} role="tabpanel" aria-label={current.label} className="flex min-w-0 flex-col gap-2">
        {showTokenStatusHint && (
          <Text type="supporting" color="secondary">
            {current.embedsToken ? t('accessKeys.connectQuickHint') : t('accessKeys.connectQuickEnvHint')}
          </Text>
        )}
        {/* Scrolled sideways, not wrapped: a wrapped command breaks after its "--" and inside its
            quotes, and reads as several lines where the shell expects one. */}
        <CodeBlock
          code={snippet}
          language={current.id === 'claude-desktop' ? 'json' : 'bash'}
          hasLanguageLabel={false}
          hasCopyButton
          size="sm"
          width="100%"
        />
        {current.id === 'codex' && (
          <Text type="supporting" color="secondary">{t('accessKeys.connectCodexHint')}</Text>
        )}
        {current.id === 'claude-desktop' && (
          <Text type="supporting" color="secondary">{t('accessKeys.connectDesktopHint')}</Text>
        )}
      </div>
    </div>
  )
}
