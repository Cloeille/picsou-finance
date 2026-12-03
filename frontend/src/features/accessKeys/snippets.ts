export type McpClientId =
  | 'claude-code'
  | 'codex'
  | 'antigravity'
  | 'gemini-cli'
  | 'claude-desktop'

export interface McpClientDefinition {
  id: McpClientId
  label: string
  /** Whether the generated snippet embeds the bearer token directly. */
  embedsToken: boolean
}

export const DEFAULT_MCP_TOKEN_PLACEHOLDER = 'psk_YOUR_KEY'

export const MCP_CLIENTS: readonly McpClientDefinition[] = [
  { id: 'claude-code', label: 'Claude Code', embedsToken: true },
  { id: 'codex', label: 'Codex', embedsToken: false },
  { id: 'antigravity', label: 'Antigravity', embedsToken: true },
  { id: 'gemini-cli', label: 'Gemini CLI', embedsToken: true },
  { id: 'claude-desktop', label: 'Claude Desktop', embedsToken: true },
]

/**
 * Wraps a value in double quotes so URLs (including IPv6 literals like
 * `http://[::1]:8080/mcp` in zsh) stay intact across bash, zsh, and PowerShell,
 * while backslash-escaping POSIX double-quote metacharacters and stripping
 * newlines as defense-in-depth.
 */
export function quoteDoubleShellArg(value: string): string {
  const singleLine = value.replace(/[\r\n]+/g, '')
  const escaped = singleLine.replace(/[\\"`$]/g, '\\$&')
  return `"${escaped}"`
}

export function buildMcpClientSnippet(
  client: McpClientId,
  endpoint: string,
  token: string = DEFAULT_MCP_TOKEN_PLACEHOLDER,
): string {
  const authHeader = quoteDoubleShellArg(`Authorization: Bearer ${token}`)
  const quotedEndpoint = quoteDoubleShellArg(endpoint)

  switch (client) {
    case 'claude-code':
      // Keep variadic `--header` after positional `<name> <url>` for Commander.js.
      return `claude mcp add -s user --transport http picsou ${quotedEndpoint} --header ${authHeader}`
    case 'codex':
      return `codex mcp add picsou --url ${quotedEndpoint} --bearer-token-env-var PICSOU_API_KEY`
    case 'antigravity':
      // `agy mcp add` requires all flags before `<name> <url>`.
      return `agy mcp add --header ${authHeader} picsou ${quotedEndpoint}`
    case 'gemini-cli':
      // Place options before `<name> <url>` so yargs does not treat them as stdio args.
      return `gemini mcp add -s user --transport http --header ${authHeader} picsou ${quotedEndpoint}`
    case 'claude-desktop':
      return JSON.stringify(
        {
          mcpServers: {
            picsou: {
              command: 'npx',
              args: ['mcp-remote', endpoint, '--header', `Authorization: Bearer ${token}`],
            },
          },
        },
        null,
        2,
      )
  }
}
