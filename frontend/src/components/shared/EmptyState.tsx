import { Package } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { cn } from '@/lib/utils'

interface EmptyStateProps {
  icon?: React.ReactNode
  title: string
  description?: string
  className?: string
  action?: {
    label: string
    onClick: () => void
  }
}

export function EmptyState({ icon, title, description, className, action }: EmptyStateProps) {
  return (
    <div className={cn("flex flex-col items-center justify-center py-12 text-center", className)}>
      <div className="text-muted-foreground/50 mb-4">
        {icon || <Package className="size-12" />}
      </div>
      <h3 className="text-base font-semibold">{title}</h3>
      {description && (
        <p className="mt-1.5 max-w-md text-sm/relaxed text-muted-foreground">{description}</p>
      )}
      {action && (
        // Secondary: an empty list's way out is never the page's main action.
        <Button label={action.label} variant="secondary" onClick={action.onClick} className="mt-4" />
      )}
    </div>
  )
}
