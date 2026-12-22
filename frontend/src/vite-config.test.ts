// @vitest-environment node
import { loadConfigFromFile } from 'vite'
import { describe, expect, it } from 'vitest'

describe('vite.config.ts dev proxy', () => {
  it('registers /mcp inside server.proxy rather than as a top-level server key', async () => {
    const loaded = await loadConfigFromFile({ command: 'serve', mode: 'development' }, 'vite.config.ts')
    const server = loaded?.config.server as Record<string, unknown> | undefined
    const proxy = server?.proxy as Record<string, unknown> | undefined
    expect(proxy).toHaveProperty('/mcp')
    expect(proxy).toHaveProperty('/api')
    expect(server).not.toHaveProperty('/mcp')
  })
})
