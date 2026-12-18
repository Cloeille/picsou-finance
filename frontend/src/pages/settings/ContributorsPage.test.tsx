import '@testing-library/jest-dom/vitest'
import { cleanup, render, screen, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import i18next from 'i18next'
import { MemoryRouter } from 'react-router'
import de from '@/i18n/locales/de.json'
import en from '@/i18n/locales/en.json'
import es from '@/i18n/locales/es.json'
import fr from '@/i18n/locales/fr.json'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${JSON.stringify(options)}` : key,
    i18n: { language: 'en' },
  }),
}))

const { ContributorsPage } = await import('./ContributorsPage')
const bundled = (await import('./contributors.json')).default

function contributor(login: string, commits: number, name: string | null = null) {
  return { login, name, avatar: `${login}.png`, commits, mergedPullRequests: 2, additions: 1200, deletions: 34 }
}

const DATA = {
  generatedAt: '2026-11-30',
  contributors: [
    contributor('alice', 40, 'Alice Martin'),
    contributor('bob', 30),
    contributor('carol', 20),
    { ...contributor('dave', 10), avatar: null },
  ],
}

function list(name: string) {
  return screen.getByRole('list', { name })
}

describe('ContributorsPage', () => {
  afterEach(cleanup)

  it('puts the three first contributors on the podium in rank order', () => {
    render(<MemoryRouter><ContributorsPage data={DATA} /></MemoryRouter>)

    const places = within(list('settings.contributors.podium')).getAllByRole('listitem')
    expect(places.map((place) => within(place).getByText(/^@/).textContent)).toEqual(['@alice', '@bob', '@carol'])
    expect(within(places[0]).getByText('Alice Martin')).toBeInTheDocument()
    expect(within(places[1]).getByText('bob')).toBeInTheDocument()
    expect(within(places[0]).getByText('settings.contributors.rank {"rank":1}')).toBeInTheDocument()
    expect(places[0].querySelector('img[src="/contributors/alice.png"]')).not.toBeNull()
  })

  it('lists the contributors after the podium with commits, merged pull requests, lines and a named profile link', () => {
    render(<MemoryRouter><ContributorsPage data={DATA} /></MemoryRouter>)

    const rows = within(list('settings.contributors.ranking')).getAllByRole('listitem')
    expect(rows).toHaveLength(1)
    expect(rows[0]).toHaveTextContent(/^4/)
    const dave = within(rows[0]).getByRole('link', { name: 'settings.contributors.profile {"name":"dave"}' })
    expect(dave).toHaveAttribute('href', 'https://github.com/dave')
    expect(dave).toHaveAttribute('target', '_blank')
    expect(dave).toHaveTextContent('settings.contributors.commits {"count":10,"value":"10"}')
    expect(dave).toHaveTextContent('settings.contributors.mergedPullRequests {"count":2,"value":"2"}')
    expect(within(dave).getByText(/^settings\.contributors\.lines/)).toBeInTheDocument()
    const added = within(dave).getByText(/^\+1[\s\u00a0,]200$/)
    const removed = within(dave).getByText(/^−34$/)
    expect(added).toBeVisible()
    expect(added.className).toContain('emerald')
    // Removing code is no failure: red is kept for those, so removed lines stay grey.
    expect(removed.className).toContain('text-muted-foreground')
    expect(removed.className).not.toContain('destructive')
    // Without a picture, the avatar draws the name's initial (in CSS) instead of an image.
    expect(dave.querySelector('img')).toBeNull()
  })

  it('keeps uniform top spacing below the desktop column header on the first ranking row', () => {
    render(<MemoryRouter><ContributorsPage data={DATA} /></MemoryRouter>)

    const rankingList = list('settings.contributors.ranking')
    expect(rankingList).not.toHaveClass('-my-2')
    expect(rankingList).toHaveClass('xl:mt-0')
  })

  it('links back to the System tab of Settings', () => {
    render(<MemoryRouter><ContributorsPage data={DATA} /></MemoryRouter>)

    expect(screen.getByRole('link', { name: /common\.back/ })).toHaveAttribute('href', '/settings?tab=system')
  })

  it('shows the snapshot date in the header and no podium when the snapshot is empty', () => {
    render(<MemoryRouter><ContributorsPage data={{ generatedAt: '2026-11-30', contributors: [] }} /></MemoryRouter>)

    expect(screen.getByText(/^settings\.contributors\.updatedAt/)).toBeInTheDocument()
    expect(screen.queryByRole('list', { name: 'settings.contributors.podium' })).not.toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'settings.contributors.title' })).toBeInTheDocument()
  })

  it('ships a bundled snapshot of human contributors, most commits first', () => {
    const logins = bundled.contributors.map((c) => c.login)
    expect(logins.length).toBeGreaterThan(0)
    expect(
      logins.filter(
        (login) =>
          login.endsWith('[bot]') ||
          ['claude', 'cursoragent', 'sisyphus-dev-ai'].includes(login.toLowerCase()),
      ),
    ).toEqual([])
    const commits = bundled.contributors.map((c) => c.commits)
    expect(commits).toEqual([...commits].sort((a, b) => b - a))
  })
})

describe('contributor count plurals', () => {
  const bundles = { fr, en, de, es }

  it.each([
    ['fr', '1 commit', '2 commits', '1 pull request fusionnée', '2 pull requests fusionnées'],
    ['en', '1 commit', '2 commits', '1 merged pull request', '2 merged pull requests'],
    ['de', '1 Commit', '2 Commits', '1 gemergter Pull Request', '2 gemergte Pull Requests'],
    ['es', '1 commit', '2 commits', '1 pull request fusionada', '2 pull requests fusionadas'],
  ] as const)('%s picks the singular and the plural', async (lng, oneCommit, twoCommits, onePr, twoPrs) => {
    const i18n = i18next.createInstance()
    await i18n.init({ lng, resources: { [lng]: { translation: bundles[lng] } } })
    const t = (key: string, count: number) => i18n.t(`settings.contributors.${key}`, { count, value: String(count) })

    expect([t('commits', 1), t('commits', 2), t('mergedPullRequests', 1), t('mergedPullRequests', 2)]).toEqual([
      oneCommit,
      twoCommits,
      onePr,
      twoPrs,
    ])
  })
})
