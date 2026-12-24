import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter, type InitialEntry } from 'react-router'
import { describe, expect, it, vi } from 'vitest'
import { PageHeader } from './PageHeader'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

function renderHeader(
  props: React.ComponentProps<typeof PageHeader>,
  entry: InitialEntry = '/accounts/42',
) {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <PageHeader {...props} />
    </MemoryRouter>,
  )
}

describe('PageHeader title', () => {
  it('prints only the title, without the date it used to carry', () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-07-06T12:00:00Z'))
    try {
      const { container } = render(<PageHeader title="Budget" />)

      expect(container).toHaveTextContent(/^Budget$/)
    } finally {
      vi.useRealTimers()
    }
  })

  it('prints a surtitle when the page has one', () => {
    render(<PageHeader surtitle="Checking · Example Bank" title="Main account" />)

    expect(screen.getByText('Checking · Example Bank')).toBeInTheDocument()
    expect(screen.getByRole('heading', { level: 1, name: 'Main account' })).toBeInTheDocument()
  })
})

describe('PageHeader back control', () => {
  it('omits the back link when the back prop is not passed', () => {
    render(<PageHeader title="Dashboard" />)

    expect(screen.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument()
    expect(screen.queryByRole('link')).not.toBeInTheDocument()
  })

  it('renders a real link to the logical parent above the title and separate from actions', () => {
    renderHeader({
      surtitle: 'Checking',
      title: 'Main account',
      back: { to: '/accounts' },
      actions: <button type="button">Edit</button>,
    })

    const backLink = screen.getByRole('link', { name: 'common.back' })
    const heading = screen.getByRole('heading', { level: 1, name: 'Main account' })
    const editButton = screen.getByRole('button', { name: 'Edit' })

    expect(backLink.tagName).toBe('A')
    expect(backLink).toHaveAttribute('href', '/accounts')
    // Back link precedes the heading in DOM order (top-left above title, outside actions).
    expect(backLink.compareDocumentPosition(heading) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(editButton.parentElement).not.toContainElement(backLink)
  })

  it('uses a validated internal location.state.from path when present', () => {
    renderHeader(
      { title: 'Main account', back: { to: '/accounts' } },
      { pathname: '/accounts/42', state: { from: '/budget/transactions?month=2026-10' } },
    )

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/budget/transactions?month=2026-10',
    )
  })

  it.each([
    ['protocol-relative URL', '//evil.example/phish'],
    ['backslash-relative URL', '/\\evil.example'],
    ['absolute external URL', 'https://evil.example/accounts'],
    ['javascript URI', 'javascript:alert(1)'],
    ['relative path without leading slash', 'accounts'],
    ['empty string', ''],
    ['control character', '/accounts\n/evil'],
    ['current path self-loop', '/accounts/42'],
  ])('rejects invalid location.state.from (%s) and falls back to the logical parent', (_label, from) => {
    renderHeader(
      { title: 'Main account', back: { to: '/accounts' } },
      { pathname: '/accounts/42', state: { from } },
    )

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/accounts')
  })

  it('ignores non-string location.state.from values', () => {
    renderHeader(
      { title: 'Main account', back: { to: '/accounts' } },
      { pathname: '/accounts/42', state: { from: 42 } },
    )

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/accounts')
  })

  it('always targets the logical parent when ignoreState is set', () => {
    renderHeader(
      { title: 'Verify', back: { to: '/login', ignoreState: true } },
      { pathname: '/login/mfa', state: { from: '/dashboard' } },
    )

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/login')
  })

  it('supports a custom label override', () => {
    renderHeader({ title: 'Sub-page', back: { to: '/settings?tab=system', label: 'Custom' } })

    expect(screen.getByRole('link', { name: 'Custom' })).toHaveAttribute(
      'href',
      '/settings?tab=system',
    )
  })
})
