import { useTranslation } from 'react-i18next'
import type { TFunction } from 'i18next'
import { Avatar } from '@astryxdesign/core/Avatar'
import { Badge } from '@astryxdesign/core/Badge'
import { Card } from '@astryxdesign/core/Card'
import { ClickableCard } from '@astryxdesign/core/ClickableCard'
import { Text } from '@astryxdesign/core/Text'
import { CardHeader } from '@/components/shared/CardHeader'
import { PageHeader } from '@/components/shared/PageHeader'
import { signedAmountClass } from '@/lib/money'
import { cn, formatDate, formatNumber } from '@/lib/utils'
import snapshot from './contributors.json'

/** One row of `contributors.json`, written by `.github/scripts/contributors.py`. */
export interface Contributor {
  login: string
  name: string | null
  avatar: string | null
  commits: number
  mergedPullRequests: number
  additions: number
  deletions: number
}

export interface ContributorsSnapshot {
  generatedAt: string
  /** Most commits first, bots excluded. */
  contributors: Contributor[]
}

const BUNDLED: ContributorsSnapshot = snapshot

function profileLabel(contributor: Contributor, t: TFunction): string {
  return t('settings.contributors.profile', { name: contributor.name ?? contributor.login })
}

/** A ranking row's link to the GitHub profile; the podium's cards are links of their own. */
function ProfileLink({
  contributor,
  className,
  children,
}: {
  contributor: Contributor
  className: string
  children: React.ReactNode
}) {
  const { t } = useTranslation()
  return (
    <a
      href={`https://github.com/${contributor.login}`}
      target="_blank"
      rel="noreferrer"
      aria-label={profileLabel(contributor, t)}
      className={className}
    >
      {children}
    </a>
  )
}

/** Decorative: the name beside it says who it is. Without a picture, the name's initials. */
function ContributorAvatar({ contributor, size }: { contributor: Contributor; size: 32 | 60 }) {
  return (
    <Avatar
      name={contributor.name ?? contributor.login}
      src={contributor.avatar ? `/contributors/${contributor.avatar}` : undefined}
      alt=""
      size={size}
      tooltip={false}
      className="shrink-0"
    />
  )
}

function Identity({ contributor }: { contributor: Contributor }) {
  return (
    <div className="min-w-0">
      <Text weight="semibold" display="block" className="truncate">{contributor.name ?? contributor.login}</Text>
      <Text type="supporting" color="secondary" display="block" className="truncate">@{contributor.login}</Text>
    </div>
  )
}

/**
 * Commits, merged pull requests and lines, in Ledger Ink: they are the figures the page is for.
 * Added lines are growth, in green; removed lines stay grey, since red is kept for an overrun, a
 * delay or a failure and taking code out is none of these. `columns` lays the four figures on a
 * fixed grid so every row of the ranking lines up.
 */
function Counts({
  contributor,
  className,
  columns = false,
}: {
  contributor: Contributor
  className?: string
  columns?: boolean
}) {
  const { t } = useTranslation()
  const additions = (
    <span className={signedAmountClass(contributor.additions)}>+{formatNumber(contributor.additions)}</span>
  )
  const deletions = (
    <span className="text-muted-foreground">−{formatNumber(contributor.deletions)}</span>
  )
  const commits = t('settings.contributors.commits', {
    count: contributor.commits,
    value: formatNumber(contributor.commits),
  })
  const pulls = t('settings.contributors.mergedPullRequests', {
    count: contributor.mergedPullRequests,
    value: formatNumber(contributor.mergedPullRequests),
  })
  return (
    <p className={cn('tabular-nums text-foreground', className)}>
      {columns ? (
        <>
          {/* Wide screens show bare figures under the table header; the full phrase stays for screen readers. */}
          <span>
            <span className="xl:sr-only">{commits}</span>
            <span aria-hidden="true" className="hidden xl:inline">{formatNumber(contributor.commits)}</span>
          </span>
          <span>
            <span className="xl:sr-only">{pulls}</span>
            <span aria-hidden="true" className="hidden xl:inline">{formatNumber(contributor.mergedPullRequests)}</span>
          </span>
        </>
      ) : (
        <>
          <span>{commits}</span>
          <span>{pulls}</span>
        </>
      )}
      <span className={columns ? 'contents' : undefined}>
        <span aria-hidden="true" className={columns ? 'contents' : 'inline-flex flex-wrap gap-x-2'}>
          {additions}
          {deletions}
        </span>
        <span className="sr-only">
          {t('settings.contributors.lines', {
            additions: formatNumber(contributor.additions),
            deletions: formatNumber(contributor.deletions),
          })}
        </span>
      </span>
    </p>
  )
}

/**
 * Each step of the podium is a little narrower than the one before and starts a little lower. The
 * figures keep one size on all three, so the narrowest card stays readable.
 *
 * The podium stands from 40rem of page width, read from the page itself (its root is the
 * container): at 768 px the sidebar left the third column 116 px and cut the names and line
 * counts. Below, the three cards are rows like the ranking.
 */
const PODIUM_OFFSETS = ['', '@[40rem]:mt-5', '@[40rem]:mt-10'] as const

export function ContributorsPage({ data = BUNDLED }: { data?: ContributorsSnapshot }) {
  const { t } = useTranslation()
  const podium = data.contributors.slice(0, 3)

  return (
    <div className="@container flex flex-col space-y-4">
      <PageHeader
        back={{ to: '/settings?tab=system' }}
        surtitle={t('settings.contributors.updatedAt', { date: formatDate(data.generatedAt) })}
        title={t('settings.contributors.title')}
      />

      {podium.length > 0 && (
        <ol aria-label={t('settings.contributors.podium')} className="grid gap-4 @[40rem]:grid-cols-[minmax(0,1.2fr)_minmax(0,1.05fr)_minmax(0,0.95fr)] @[40rem]:items-start">
          {podium.map((contributor, index) => (
            <li key={contributor.login} className={cn('min-w-0', PODIUM_OFFSETS[index])}>
              <ClickableCard
                label={profileLabel(contributor, t)}
                href={`https://github.com/${contributor.login}`}
                target="_blank"
                padding={5}
              >
                <div className="flex items-center gap-4 @[40rem]:flex-col @[40rem]:gap-3 @[40rem]:text-center">
                  <ContributorAvatar contributor={contributor} size={60} />
                  <div className="flex min-w-0 flex-1 flex-col items-start gap-2 @[40rem]:max-w-full @[40rem]:flex-none @[40rem]:items-center">
                    <Badge label={t('settings.contributors.rank', { rank: index + 1 })} />
                    <Identity contributor={contributor} />
                    <Counts contributor={contributor} className="flex flex-col gap-0.5 text-sm" />
                  </div>
                </div>
              </ClickableCard>
            </li>
          ))}
        </ol>
      )}

      {data.contributors.length > podium.length && (
      <Card padding={5}>
        <CardHeader title={t('settings.contributors.ranking')} />
        <div>
          <div
            aria-hidden="true"
            className="-mt-2 hidden justify-end border-b border-border/60 pb-2 text-xs text-muted-foreground xl:flex"
          >
            <div className="grid grid-cols-[5.5rem_8rem_6.5rem_6.5rem] gap-x-4 text-right">
              <span>{t('settings.contributors.columns.commits')}</span>
              <span>{t('settings.contributors.columns.pullRequests')}</span>
              <span>{t('settings.contributors.columns.added')}</span>
              <span>{t('settings.contributors.columns.removed')}</span>
            </div>
          </div>
          <ol aria-label={t('settings.contributors.ranking')} className="-mb-2 -mt-2 divide-y divide-border/60 xl:mt-0">
            {data.contributors.slice(podium.length).map((contributor, offset) => {
              const index = podium.length + offset
              return (
              <li key={contributor.login}>
                <ProfileLink
                  contributor={contributor}
                  className="-mx-2 flex items-start gap-3 rounded-lg px-2 py-2.5 transition-colors hover:bg-[var(--color-overlay-hover)] xl:items-center"
                >
                  <span className="w-6 shrink-0 pt-1.5 text-right text-sm tabular-nums text-muted-foreground xl:pt-0">
                    {index + 1}
                  </span>
                  <ContributorAvatar contributor={contributor} size={32} />
                  <div className="min-w-0 flex-1 xl:flex xl:items-center xl:justify-between xl:gap-4">
                    <Identity contributor={contributor} />
                    <Counts
                      contributor={contributor}
                      columns
                      className="mt-1 flex flex-wrap gap-x-3 text-xs sm:text-sm xl:mt-0 xl:grid xl:shrink-0 xl:grid-cols-[5.5rem_8rem_6.5rem_6.5rem] xl:gap-x-4 xl:text-right"
                    />
                  </div>
                </ProfileLink>
              </li>
              )
            })}
          </ol>
        </div>
      </Card>
      )}
    </div>
  )
}
