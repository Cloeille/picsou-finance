import type { ReactNode } from 'react'
import { BottomSheet } from '@astryxdesign/core/BottomSheet'
import { Drawer, DrawerHeader } from '@astryxdesign/core/Drawer'
import { Layout, LayoutContent, LayoutFooter } from '@astryxdesign/core/Layout'
import { useIsMobile } from '@/hooks/use-mobile'

/**
 * The details of one row (an operation, a position): a drawer at the side from 768 px, which keeps
 * the list in sight, and a sheet rising from the bottom on a phone, under the thumb. Both share one
 * header (the row's name, what it is under it, a close button) and one padding, the 24 px of the
 * app's dialogs.
 */
export function DetailPanel({
  isOpen,
  onClose,
  title,
  subtitle,
  footer,
  width = 420,
  phoneHeight = 'hug',
  children,
}: {
  isOpen: boolean
  onClose: () => void
  /** The row's name: the panel's heading and its accessible name. */
  title: string
  subtitle?: ReactNode
  /** Actions on the row, along the bottom edge. */
  footer?: ReactNode
  /** The drawer's width from 768 px: 420 for a few facts, more for a chart. */
  width?: number
  /**
   * The sheet's height on a phone. `hug` fits a few facts; `tall` holds a long list at its full
   * height, so the header and the footer stay pinned while the list scrolls between them.
   */
  phoneHeight?: 'hug' | 'tall'
  children: ReactNode
}) {
  const isPhone = useIsMobile()
  const onOpenChange = (open: boolean) => { if (!open) onClose() }
  const layout = (
    <Layout
      header={<DrawerHeader title={title} subtitle={subtitle} onOpenChange={onOpenChange} />}
      content={<LayoutContent>{children}</LayoutContent>}
      footer={footer ? <LayoutFooter>{footer}</LayoutFooter> : undefined}
    />
  )
  return isPhone ? (
    <BottomSheet isOpen={isOpen} onOpenChange={onOpenChange} label={title} height={phoneHeight} padding={6}>
      {layout}
    </BottomSheet>
  ) : (
    <Drawer isOpen={isOpen} onOpenChange={onOpenChange} label={title} width={width} padding={6}>
      {layout}
    </Drawer>
  )
}
