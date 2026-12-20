import type { ComponentType } from 'react'
import { SelectableCard } from '@astryxdesign/core/SelectableCard'
import { Text } from '@astryxdesign/core/Text'
import { CheckCircle, Circle } from '@phosphor-icons/react'

interface IntegrationCardProps {
  icon: ComponentType<{ className?: string }>
  title: string
  description: string
  checked: boolean
  onToggle: () => void
}

/**
 * One service on the integration picker: its logo, its name and what it brings. The whole card
 * is the checkbox (Astryx keeps a real one inside it); the mark on the right says ticked or not
 * without relying on the card's tint alone.
 */
export function IntegrationCard({ icon: Logo, title, description, checked, onToggle }: IntegrationCardProps) {
  const Mark = checked ? CheckCircle : Circle
  return (
    <SelectableCard label={title} isSelected={checked} onChange={onToggle} padding={4} height="100%">
      <div className="flex items-start gap-3">
        <Logo className="mt-0.5 size-6 shrink-0 text-foreground" />
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <Text weight="medium">{title}</Text>
          <Text type="supporting" color="secondary">{description}</Text>
        </div>
        <Mark
          weight={checked ? 'fill' : 'regular'}
          className={checked ? 'size-5 shrink-0 text-primary' : 'size-5 shrink-0 text-muted-foreground/50'}
          aria-hidden="true"
        />
      </div>
    </SelectableCard>
  )
}
