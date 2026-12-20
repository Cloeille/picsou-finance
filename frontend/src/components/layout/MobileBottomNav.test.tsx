import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: 'fr', changeLanguage: () => {} },
  }),
}))

const { MobileBottomNav } = await import('./MobileBottomNav')

function renderAt(path: string, { menuOpen = false, onOpenMenu = () => {} } = {}) {
  render(
    <MemoryRouter initialEntries={[path]}>
      <MobileBottomNav menuOpen={menuOpen} onOpenMenu={onOpenMenu} />
    </MemoryRouter>,
  )
  return screen.getByRole('navigation', { name: 'nav.tabBar' })
}

const more = (bar: HTMLElement) => within(bar).getByRole('button', { name: 'nav.more' })
// The highlighted tab is the one drawn in the accent colour.
const lit = (el: HTMLElement) => el.classList.contains('text-primary')

describe('MobileBottomNav', () => {
  it('shows the four daily destinations by their visible names, then More', () => {
    const bar = renderAt('/')

    expect(within(bar).getAllByRole('link').map((link) => [link.textContent, link.getAttribute('href')])).toEqual([
      ['nav.dashboard', '/'],
      ['nav.accounts', '/accounts'],
      ['nav.budget', '/budget'],
      ['nav.goals', '/goals'],
    ])
    expect(more(bar)).toHaveAttribute('aria-haspopup', 'dialog')
  })

  it('marks the tab of the page shown, its sub-pages included', () => {
    const bar = renderAt('/accounts/12')

    const current = within(bar).getAllByRole('link').filter((link) => link.getAttribute('aria-current') === 'page')
    expect(current.map((link) => link.getAttribute('href'))).toEqual(['/accounts'])
    expect(lit(more(bar))).toBe(false)
  })

  it('keeps Accounts current on the connections page, which belongs to it', () => {
    const bar = renderAt('/sync?tab=bnp')

    const current = within(bar).getAllByRole('link').filter((link) => link.getAttribute('aria-current') === 'page')
    expect(current.map((link) => link.getAttribute('href'))).toEqual(['/accounts'])
    expect(lit(current[0])).toBe(true)
    expect(lit(more(bar))).toBe(false)
  })

  it('lights More on a page the tabs do not hold, so the bar still says where you are', () => {
    const bar = renderAt('/settings/family')

    expect(within(bar).queryAllByRole('link', { current: 'page' })).toEqual([])
    expect(lit(more(bar))).toBe(true)
  })

  it.each(['/does-not-exist', '/error/500'])('lights nothing on %s, which no tab or menu entry leads to', (path) => {
    const bar = renderAt(path)

    expect(within(bar).queryAllByRole('link', { current: 'page' })).toEqual([])
    expect(lit(more(bar))).toBe(false)
  })

  it('lights More on Administration, reached from the account menu', () => {
    expect(lit(more(renderAt('/admin')))).toBe(true)
  })

  it('opens the menu from More, and says when it is open', () => {
    const onOpenMenu = vi.fn()
    const bar = renderAt('/', { onOpenMenu })

    expect(more(bar)).toHaveAttribute('aria-expanded', 'false')
    fireEvent.click(more(bar))
    expect(onOpenMenu).toHaveBeenCalledOnce()
  })

  it('reports an open menu on More', () => {
    const bar = renderAt('/', { menuOpen: true })

    expect(more(bar)).toHaveAttribute('aria-expanded', 'true')
    expect(lit(more(bar))).toBe(true)
  })
})
