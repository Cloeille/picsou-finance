import { useLocation } from 'react-router'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { ArrowLeft } from '@phosphor-icons/react'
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
 * Consistent sub-page Back control. An Astryx button with `href` renders a real link through the
 * app's `LinkProvider` (React Router), so middle-click, Cmd/Ctrl-click and context menus work
 * natively. The negative margin lines its text up with the page title under it.
 */
export function BackLink({ to, label, ignoreState = false, className }: BackLinkProps) {
  const { t } = useTranslation()
  const location = useLocation()
  const currentPath = `${location.pathname}${location.search}`
  const target = ignoreState ? to : resolveBackTarget(to, location.state, currentPath)

  return (
    <Button
      label={label ?? t('common.back')}
      variant="ghost"
      size="sm"
      icon={<Icon icon={ArrowLeft} />}
      href={target}
      className={cn('picsou-touch-hit -ml-2 self-start', className)}
    />
  )
}
