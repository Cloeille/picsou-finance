import type { TFunction } from 'i18next'
import { describe, expect, it } from 'vitest'
import en from '@/i18n/locales/en.json'
import { READ_SCOPES, WRITE_SCOPES } from '@/features/accessKeys/scopes'
import { scopeSummary } from './scope-summary'

const t = ((key: string, opts?: Record<string, unknown>) => {
  const value = key.split('.').reduce<unknown>((acc, part) => (acc as Record<string, unknown> | undefined)?.[part], en)
  const str = typeof value === 'string' ? value : String(opts?.defaultValue ?? key)
  return Object.entries(opts ?? {}).reduce((acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)), str)
}) as unknown as TFunction

describe('scopeSummary', () => {
  it('names the permissions held, one line per group, read first', () => {
    expect(scopeSummary(['accounts:write', 'dashboard:read', 'accounts:read'], t)).toEqual([
      'Read: Dashboard, Accounts',
      `Write & actions: ${en.accessKeys.scopes.accounts_write.label}`,
    ])
  })

  it('says "all" for a whole group rather than listing it', () => {
    expect(scopeSummary([...READ_SCOPES, ...WRITE_SCOPES], t)).toEqual(['Read: all', 'Write & actions: all'])
  })

  it('draws nothing for a key without scopes', () => {
    expect(scopeSummary([], t)).toEqual([])
  })
})
