import { Link, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { DotsThreeOutline } from '@phosphor-icons/react'
import type { Icon as PhosphorIcon } from '@phosphor-icons/react'
import { cn } from '@/lib/utils'
import { prefetchRoute } from '@/app/route-prefetch'
import { MORE_MENU_ITEMS, TAB_BAR_ITEMS, isNavActive } from './sidebar-nav-items'

const tabClass = (active: boolean) => cn(
  'flex min-h-14 min-w-0 flex-col items-center justify-center gap-0.5 rounded-lg px-1 pt-1.5 pb-1 text-xs font-medium outline-offset-[-2px] transition-colors',
  active ? 'text-primary' : 'text-muted-foreground hover:text-foreground',
)

function TabContent({ icon: Glyph, label, active }: { icon: PhosphorIcon; label: string; active: boolean }) {
  return (
    <>
      <Glyph className="size-6 shrink-0" weight={active ? 'fill' : 'regular'} aria-hidden="true" />
      <span className="max-w-full truncate">{label}</span>
    </>
  )
}

/**
 * The phone's tab bar, below 1024 px where the menu leaves the screen: the four daily
 * destinations, labelled, and More, which opens the menu with everything else (analysis, family,
 * settings, the account). More is lit while the page shown is one of those, so the bar always
 * says where you are; an error page lights nothing.
 */
export function MobileBottomNav({ menuOpen, onOpenMenu }: { menuOpen: boolean; onOpenMenu: () => void }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const elsewhere = MORE_MENU_ITEMS.some((item) => isNavActive(item, pathname))

  return (
    <nav
      aria-label={t('nav.tabBar')}
      className="fixed inset-x-0 bottom-0 z-40 border-t border-border bg-background pr-[env(safe-area-inset-right)] pb-[env(safe-area-inset-bottom)] pl-[env(safe-area-inset-left)] lg:hidden"
    >
      {/* Equal columns, except that one never gets narrower than its name: at 360 px a fifth
          is 72 px, and "Presupuesto" needs 80 px with its padding. That column takes them and
          the four others share the rest. */}
      <div className="mx-auto grid max-w-xl grid-cols-[repeat(5,minmax(min-content,1fr))]">
        {TAB_BAR_ITEMS.map((item) => {
          const active = isNavActive(item, pathname)
          return (
            // A plain link with our own `aria-current`: NavLink only knows its own path, and the
            // Accounts tab is also the current one on the connections page.
            <Link
              key={item.path}
              to={item.path}
              aria-current={active ? 'page' : undefined}
              className={tabClass(active)}
              onMouseEnter={() => prefetchRoute(item.path)}
              onFocus={() => prefetchRoute(item.path)}
              onTouchStart={() => prefetchRoute(item.path)}
            >
              <TabContent icon={item.icon} label={t(item.labelKey)} active={active} />
            </Link>
          )
        })}
        <button
          type="button"
          className={tabClass(menuOpen || elsewhere)}
          aria-haspopup="dialog"
          aria-expanded={menuOpen}
          onClick={onOpenMenu}
        >
          <TabContent icon={DotsThreeOutline} label={t('nav.more')} active={menuOpen || elsewhere} />
        </button>
      </div>
    </nav>
  )
}
