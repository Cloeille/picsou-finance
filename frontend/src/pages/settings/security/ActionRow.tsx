import type { ReactNode } from 'react'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import type { Icon as PhosphorIcon } from '@phosphor-icons/react'

interface ActionRowProps {
  icon?: PhosphorIcon
  label: ReactNode
  description?: ReactNode
  /** Why the action is greyed out, or what to know before pressing it; `noteId` names it. */
  note?: ReactNode
  noteId?: string
  /** The row's buttons. */
  children?: ReactNode
}

/**
 * One thing of a security card and what can be done with it. Side by side once the card has
 * room (its parent is an `@container`); on a phone the buttons go under the words, at full width,
 * so a long label such as "Turn off password sign-in" never squeezes the text beside it.
 */
export function ActionRow({ icon, label, description, note, noteId, children }: ActionRowProps) {
  return (
    <div className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0 @[34rem]:flex-row @[34rem]:items-center @[34rem]:justify-between @[34rem]:gap-6">
      <div className="flex min-w-0 items-start gap-3">
        {icon && (
          <span className="mt-0.5 flex shrink-0 text-muted-foreground">
            <Icon icon={icon} />
          </span>
        )}
        <div className="flex min-w-0 flex-col gap-0.5">
          <Text weight="medium" className="break-words">{label}</Text>
          {description && <Text type="supporting" color="secondary" hasTabularNumbers>{description}</Text>}
          {note && <Text id={noteId} type="supporting" color="secondary">{note}</Text>}
        </div>
      </div>
      {children && (
        // 12px between stacked buttons: their 44px touch areas meet without overlapping.
        <div className="flex shrink-0 flex-col gap-3 [&>*]:w-full @[34rem]:flex-row @[34rem]:gap-2 @[34rem]:[&>*]:w-auto">
          {children}
        </div>
      )}
    </div>
  )
}
