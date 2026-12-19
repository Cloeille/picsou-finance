import type { TFunction } from 'i18next'
import { READ_SCOPES, WRITE_SCOPES, scopeGroup, scopeI18nKey } from '@/features/accessKeys/scopes'

const GROUPS = [
  { group: 'read', all: READ_SCOPES, labelKey: 'accessKeys.groupRead' },
  { group: 'write', all: WRITE_SCOPES, labelKey: 'accessKeys.groupWrite' },
] as const

/**
 * What a key or an app may do, in words: one line per group it reaches, such as
 * "Read: Accounts, Dashboard", or "Read: all" once it holds the whole group. The scope ids
 * (`accounts:read`) are the server's vocabulary, not the member's.
 */
export function scopeSummary(scopes: readonly string[], t: TFunction): string[] {
  const lines: string[] = []
  for (const { group, all, labelKey } of GROUPS) {
    const held = scopes.filter((scope) => scopeGroup(scope) === group)
    if (held.length === 0) continue
    const names = all.every((scope) => held.includes(scope))
      ? t('accessKeys.summaryAll')
      // A scope this version does not know yet still shows, under its own id.
      : held.map((scope) => t(`accessKeys.scopes.${scopeI18nKey(scope)}.label`, { defaultValue: scope })).join(', ')
    lines.push(`${t('common.labelColon', { label: t(labelKey) })} ${names}`)
  }
  return lines
}
