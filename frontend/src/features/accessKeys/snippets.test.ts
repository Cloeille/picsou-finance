import { describe, expect, it } from 'vitest'
import {
  buildMcpClientSnippet,
  DEFAULT_MCP_TOKEN_PLACEHOLDER,
  MCP_CLIENTS,
  quoteDoubleShellArg,
} from './snippets'

describe('MCP quick-connect snippets', () => {
  const endpoint = 'https://picsou.example.com/mcp'

  it('lists five clients including the existing Claude Desktop option', () => {
    expect(MCP_CLIENTS.map((c) => c.id)).toEqual([
      'claude-code',
      'codex',
      'antigravity',
      'gemini-cli',
      'claude-desktop',
    ])
  })

  it('builds one-command Streamable HTTP CLI snippets with safe flag ordering', () => {
    expect(buildMcpClientSnippet('claude-code', endpoint)).toBe(
      `claude mcp add -s user --transport http picsou "${endpoint}" --header "Authorization: Bearer ${DEFAULT_MCP_TOKEN_PLACEHOLDER}"`,
    )
    expect(buildMcpClientSnippet('codex', endpoint)).toBe(
      `codex mcp add picsou --url "${endpoint}" --bearer-token-env-var PICSOU_API_KEY`,
    )
    expect(buildMcpClientSnippet('antigravity', endpoint)).toBe(
      `agy mcp add --header "Authorization: Bearer ${DEFAULT_MCP_TOKEN_PLACEHOLDER}" picsou "${endpoint}"`,
    )
    expect(buildMcpClientSnippet('gemini-cli', endpoint)).toBe(
      `gemini mcp add -s user --transport http --header "Authorization: Bearer ${DEFAULT_MCP_TOKEN_PLACEHOLDER}" picsou "${endpoint}"`,
    )
  })

  it('embeds a custom token for inline clients and keeps Codex referencing PICSOU_API_KEY', () => {
    const token = 'psk_0123456789abcdef0123456789abcdef'
    expect(buildMcpClientSnippet('claude-code', endpoint, token)).toContain(`Bearer ${token}`)
    expect(buildMcpClientSnippet('antigravity', endpoint, token)).toContain(`Bearer ${token}`)
    expect(buildMcpClientSnippet('gemini-cli', endpoint, token)).toContain(`Bearer ${token}`)
    expect(buildMcpClientSnippet('codex', endpoint, token)).not.toContain(token)
    expect(buildMcpClientSnippet('codex', endpoint, token)).toContain('--bearer-token-env-var PICSOU_API_KEY')

    const raw = buildMcpClientSnippet('claude-desktop', endpoint, token)
    const parsed = JSON.parse(raw) as {
      mcpServers: { picsou: { command: string; args: string[] } }
    }
    expect(parsed).toEqual({
      mcpServers: {
        picsou: {
          command: 'npx',
          args: ['mcp-remote', endpoint, '--header', `Authorization: Bearer ${token}`],
        },
      },
    })
  })

  it('double-quotes IPv6 endpoints so zsh does not treat brackets as globs', () => {
    const ipv6 = 'http://[::1]:8080/mcp'
    for (const id of ['claude-code', 'codex', 'antigravity', 'gemini-cli'] as const) {
      expect(buildMcpClientSnippet(id, ipv6)).toContain(`"${ipv6}"`)
    }
  })

  it('escapes POSIX double-quote metacharacters and strips newlines', () => {
    expect(quoteDoubleShellArg('a"b$c`d\\e\nf\rg')).toBe('"a\\"b\\$c\\`d\\\\efg"')
  })
})
