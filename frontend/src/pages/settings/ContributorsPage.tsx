import { useTranslation } from 'react-i18next'
import { PageHeader } from '@/components/shared/PageHeader'
import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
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
      aria-label={t('settings.contributors.profile', { name: contributor.name ?? contributor.login })}
      className={className}
    >
      {children}
    </a>
  )
}

function ContributorAvatar({ contributor, className }: { contributor: Contributor; className?: string }) {
  return (
    <Avatar className={className}>
      {contributor.avatar && <AvatarImage src={`/contributors/${contributor.avatar}`} alt="" />}
      <AvatarFallback>{contributor.login.slice(0, 2).toUpperCase()}</AvatarFallback>
    </Avatar>
  )
}

function Identity({ contributor, size }: { contributor: Contributor; size: 'base' | 'sm' }) {
  return (
    <div className="min-w-0">
      <p className={cn('truncate font-semibold text-foreground', size === 'base' ? 'text-base' : 'text-sm')}>
        {contributor.name ?? contributor.login}
      </p>
      <p className={cn('truncate text-muted-foreground', size === 'base' ? 'text-sm' : 'text-xs')}>
        @{contributor.login}
      </p>
    </div>
  )
}

/**
 * Commits, merged pull requests and lines, in Ledger Ink: they are the figures the page is for.
 * Added lines use Growth Green and removed lines Alert Red, like every signed figure.
 * `columns` lays the four figures on a fixed grid so every row of the ranking lines up.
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
    <span className={signedAmountClass(-contributor.deletions)}>−{formatNumber(contributor.deletions)}</span>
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
        <span aria-hidden="true" className={columns ? 'contents' : 'inline-flex gap-2'}>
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

export function ContributorsPage({ data = BUNDLED }: { data?: ContributorsSnapshot }) {
  const { t } = useTranslation()
  const podium = data.contributors.slice(0, 3)

  return (
    <div className="space-y-6">
      <PageHeader
        back={{ to: '/settings?tab=system' }}
        surtitle={t('settings.contributors.updatedAt', { date: formatDate(data.generatedAt) })}
        title={t('settings.contributors.title')}
      />

      {podium.length > 0 && (
        <ol aria-label={t('settings.contributors.podium')} className="grid gap-4 sm:grid-cols-3 sm:items-start">
          {podium.map((contributor, index) => (
            <li key={contributor.login} className={cn('min-w-0', index > 0 && 'sm:mt-6')}>
              <ProfileLink
                contributor={contributor}
                className="flex items-center gap-4 rounded-xl border border-border/60 bg-card p-4 transition-colors hover:bg-muted/35 sm:flex-col sm:gap-3 sm:p-5 sm:text-center"
              >
                <ContributorAvatar
                  contributor={contributor}
                  className={cn('size-14', index === 0 ? 'sm:size-20' : 'sm:size-16')}
                />
                <div className="min-w-0 flex-1 space-y-2 sm:max-w-full sm:flex-none">
                  <Badge variant={index === 0 ? 'default' : 'secondary'} className="tabular-nums">
                    {t('settings.contributors.rank', { rank: index + 1 })}
                  </Badge>
                  <Identity contributor={contributor} size="base" />
                  <Counts contributor={contributor} className="flex flex-col gap-0.5 text-sm" />
                </div>
              </ProfileLink>
            </li>
          ))}
        </ol>
      )}

      {data.contributors.length > podium.length && (
      <Card>
        <CardHeader>
          <CardTitle className="text-base font-semibold">{t('settings.contributors.ranking')}</CardTitle>
        </CardHeader>
        <CardContent>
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
          <ol aria-label={t('settings.contributors.ranking')} className="-my-2 divide-y divide-border/60">
            {data.contributors.slice(podium.length).map((contributor, offset) => {
              const index = podium.length + offset
              return (
              <li key={contributor.login}>
                <ProfileLink
                  contributor={contributor}
                  className="-mx-2 flex items-start gap-3 rounded-lg px-2 py-2.5 transition-colors hover:bg-muted/35 xl:items-center"
                >
                  <span className="w-6 shrink-0 pt-1.5 text-right text-sm tabular-nums text-muted-foreground xl:pt-0">
                    {index + 1}
                  </span>
                  <ContributorAvatar contributor={contributor} />
                  <div className="min-w-0 flex-1 xl:flex xl:items-center xl:justify-between xl:gap-4">
                    <Identity contributor={contributor} size="sm" />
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
        </CardContent>
      </Card>
      )}
    </div>
  )
}
