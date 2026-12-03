import { Link, useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { ArrowLeft } from '@phosphor-icons/react'
import { Button } from '@/components/ui/button'
import { resolveBackTarget } from '@/lib/back-navigation'
import { cn } from '@/lib/utils'

export interface BackLinkProps {
  /** Logical parent route used when `location.state.from` is absent or invalid. */
  to: string
  /** Optional label override; defaults to `t('common.back')`. */
  label?: string
  /** Always link to `to`, ignoring `location.state.from`. */
  ignoreState?: boolean
  className?: string
}

/**
 * Consistent sub-page Back control rendered as a real `<Link>` (via `Button asChild`)
 * so middle-click, Cmd/Ctrl-click, and context menus work natively.
 */
export function BackLink({ to, label, ignoreState = false, className }: BackLinkProps) {
  const { t } = useTranslation()
  const location = useLocation()
  const currentPath = `${location.pathname}${location.search}`
  const target = ignoreState ? to : resolveBackTarget(to, location.state, currentPath)

  return (
    <Button
      variant="ghost"
      size="sm"
      asChild
      className={cn(
        '-ml-2.5 h-10 px-2.5 text-muted-foreground hover:text-foreground sm:h-9',
        className,
      )}
    >
      <Link to={target}>
        <ArrowLeft className="size-4" aria-hidden="true" />
        {label ?? t('common.back')}
      </Link>
    </Button>
  )
}
