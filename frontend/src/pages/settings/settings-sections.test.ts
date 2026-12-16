import { describe, expect, it } from 'vitest'
import { adminRedirectTarget, requestedSection, settingsPath, visibleSections } from './settings-sections'

const MEMBER = { isAdvancedMode: true, isAdmin: false }
const ADMIN = { isAdvancedMode: true, isAdmin: true }
// The desktop app before advanced mode is turned on.
const PLAIN_DESKTOP_ADMIN = { isAdvancedMode: false, isAdmin: true }

const ids = (access: typeof MEMBER) => visibleSections(access).map((section) => section.id)
const params = (query: string) => new URLSearchParams(query)

describe('settings sections', () => {
  it('lists Administration for an administrator only, after the member sections', () => {
    expect(ids(MEMBER)).toEqual(['appearance', 'profile', 'security', 'sync', 'budget', 'api', 'system'])
    expect(ids(ADMIN)).toEqual([...ids(MEMBER), 'members', 'integrations', 'ai', 'diagnostics'])
  })

  it('keeps Applications and Administration for advanced mode', () => {
    expect(ids(PLAIN_DESKTOP_ADMIN)).toEqual(['appearance', 'profile', 'security', 'sync', 'budget', 'system'])
  })

  it('opens the section an address names, when this member may open it', () => {
    expect(requestedSection(params('tab=budget'), MEMBER)).toBe('budget')
    expect(requestedSection(params('tab=members'), MEMBER)).toBeNull()
    expect(requestedSection(params('tab=api'), PLAIN_DESKTOP_ADMIN)).toBeNull()
    expect(requestedSection(params('tab=nowhere'), ADMIN)).toBeNull()
    expect(requestedSection(params(''), ADMIN)).toBeNull()
  })

  it('lands a return from sign-in or re-authentication on Security, which reads it', () => {
    expect(requestedSection(params('resume=export'), MEMBER)).toBe('security')
    expect(requestedSection(params('sso=linked'), MEMBER)).toBe('security')
    expect(requestedSection(params('resume=export&ssoError=REAUTH_TOO_OLD'), MEMBER)).toBe('security')
  })

  it('sends each former Administration tab to the section it became', () => {
    expect(adminRedirectTarget(params('tab=members'))).toBe(settingsPath('members'))
    expect(adminRedirectTarget(params('tab=integrations'))).toBe('/settings?tab=integrations')
    expect(adminRedirectTarget(params('tab=ai'))).toBe('/settings?tab=ai')
    expect(adminRedirectTarget(params('tab=system'))).toBe('/settings?tab=diagnostics')
    expect(adminRedirectTarget(params(''))).toBe('/settings?tab=members')
    expect(adminRedirectTarget(params('tab=unknown'))).toBe('/settings?tab=members')
  })
})
