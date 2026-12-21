import { useMemo, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Badge } from '@astryxdesign/core/Badge'
import { Heading } from '@astryxdesign/core/Heading'
import { List, ListItem } from '@astryxdesign/core/List'
import { Text } from '@astryxdesign/core/Text'
import { CaretRight, MagnifyingGlass } from '@phosphor-icons/react'
import { useDesktopUnavailable } from '@/features/desktop/hooks'
import {
  ADD_ACCOUNT_GROUPS,
  ADD_ACCOUNT_SOURCES,
  matchesConnectorSearch,
  type AddAccountGroup,
  type AddAccountSourceEntry,
  type AddAccountSourceKey,
} from '@/features/sync/connector-catalog'

const GROUP_LABEL: Record<AddAccountGroup, string> = {
  banks: 'sync.categories.banks',
  investing: 'sync.categories.investing',
  cryptoAndWealth: 'sync.categories.cryptoAndWealth',
  other: 'addAccount.otherWays',
}

/** The bank search needs two letters, as the Connections page's own. */
const BANK_SEARCH_MIN_LENGTH = 2

interface AddAccountSourceListProps {
  query: string
  onPick: (key: AddAccountSourceKey) => void
  /** Opens the European bank search with what the member typed. */
  onSearchBanks: () => void
}

/**
 * The first step of "Add account": where the money is. Sources are grouped as on the
 * Connections page, so a connector sits under the same heading on both; the ways that are not a
 * connection (a property, an account kept by hand, an import) come last.
 *
 * A row is a name and a logo: the description of each connector is searched, not shown, as a
 * list of thirty two-line rows read as a wall. The three "other ways" keep theirs, since their
 * names alone ("Finary", "Manual entry") do not say what they add.
 *
 * Most banks have no connector of their own and come through the European bank search. Once the
 * member has typed a name, a last row offers that search with it, so a bank missing from the
 * list is one tap away instead of a dead end.
 */
export function AddAccountSourceList({ query, onPick, onSearchBanks }: AddAccountSourceListProps) {
  const { t } = useTranslation()
  const desktopUnavailable = useDesktopUnavailable()
  const trimmed = query.trim()
  const offersBankSearch = trimmed.length >= BANK_SEARCH_MIN_LENGTH && !desktopUnavailable('banks')

  const groups = useMemo(
    () =>
      ADD_ACCOUNT_GROUPS.map((group) => ({
        group,
        sources: ADD_ACCOUNT_SOURCES.filter(
          (source) =>
            source.group === group &&
            // The search row replaces the generic entry once there is a name to search for.
            !(offersBankSearch && source.key === 'banks') &&
            matchesConnectorSearch(source, query, t),
        ),
      })).filter(({ group, sources }) => sources.length > 0 || (group === 'banks' && offersBankSearch)),
    [offersBankSearch, query, t],
  )

  if (groups.length === 0) {
    return (
      <Text type="supporting" color="secondary" className="block py-6 text-center">
        {t('common.noResults')}
      </Text>
    )
  }

  return (
    <div className="flex flex-col gap-6">
      {groups.map(({ group, sources }) => (
        <List
          key={group}
          density="compact"
          edge="outset"
          hasDividers
          header={<Heading level={3}>{t(GROUP_LABEL[group])}</Heading>}
        >
          {sources.map((source) => (
            <SourceRow
              key={source.key}
              source={source}
              unavailable={desktopUnavailable(source.key)}
              onPick={onPick}
            />
          ))}
          {group === 'banks' && offersBankSearch && (
            <ListItem
              onClick={onSearchBanks}
              label={<span>{t('addAccount.searchEuropeanBanks', { query: trimmed })}</span>}
              startContent={<SourceDisc><MagnifyingGlass className="size-5" /></SourceDisc>}
              endContent={<CaretRight data-slot="source-arrow" className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />}
            />
          )}
        </List>
      ))}
    </div>
  )
}

function SourceRow({
  source,
  unavailable,
  onPick,
}: {
  source: AddAccountSourceEntry
  unavailable: boolean
  onPick: (key: AddAccountSourceKey) => void
}) {
  const { t } = useTranslation()
  const Logo = source.icon
  return (
    <ListItem
      onClick={() => onPick(source.key)}
      isDisabled={unavailable}
      // Nodes, not strings: Astryx cuts a string label or description on one line.
      label={<span>{t(source.labelKey)}</span>}
      description={source.group === 'other' ? <span>{t(source.descKey)}</span> : undefined}
      startContent={<SourceDisc><Logo className="size-5" /></SourceDisc>}
      endContent={
        <span className="flex items-center gap-2">
          {unavailable && <Badge label={t('desktop.unavailable')} />}
          <CaretRight data-slot="source-arrow" className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        </span>
      }
    />
  )
}

/** The logos are one-colour emblems: on a neutral disc, as on the account and connection rows. */
export function SourceDisc({ children }: { children: ReactNode }) {
  return (
    <span className="flex size-10 shrink-0 items-center justify-center rounded-full bg-muted text-foreground">
      {children}
    </span>
  )
}
