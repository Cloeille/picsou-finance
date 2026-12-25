import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { X } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { RemoteBrowserView } from '@/components/sync/RemoteBrowserView'
import { HEADER_PX } from '@/components/sync/remote-browser-viewport'
import { useIsTouchDevice } from '@/hooks/use-touch-device'
import { usePortalContainer } from '@/lib/portal-container'

interface RemoteLoginDialogProps {
  processId: string
  wsPath: string
  title: string
  onCancel: () => void
}

function withMaximumScaleOne(content: string): string {
  const kept = content
    .split(',')
    .map((directive) => directive.trim())
    .filter((directive) => directive && !directive.startsWith('maximum-scale'))
  return [...kept, 'maximum-scale=1'].join(', ')
}

/**
 * Resets a page zoom while the remote screen is open on a touch device. iOS keeps the zoom it
 * applied on a focused small input, which pushes the floating controls off screen; changing the
 * viewport meta to `maximum-scale=1` brings the page back to scale 1 and stops further auto-zoom.
 * Only that directive changes: `viewport-fit=cover` stays, or the safe-area insets drop to 0.
 * Restored on close. A PC has no such auto-zoom, so it keeps its zoom (WCAG 1.4.4).
 */
function useNoPageZoom(coarse: boolean) {
  useEffect(() => {
    if (!coarse) return
    const meta = document.querySelector<HTMLMetaElement>('meta[name="viewport"]')
    if (!meta) return
    const previous = meta.content
    meta.content = withMaximumScaleOne(previous)
    return () => {
      meta.content = previous
    }
  }, [coarse])
}

/**
 * The sidecar's Firefox, drawn full window over a WebSocket (Docker and server installs).
 * A PC gets a title bar; a phone gets the whole height and a floating cancel button, so no band
 * hides the remote page. A nested Radix dialog, so it stacks on the "Add account" dialog's focus
 * trap; drawn inside that dialog, as the page behind it is inert.
 */
export function RemoteLoginDialog({ processId, wsPath, title, onCancel }: RemoteLoginDialogProps) {
  const { t } = useTranslation()
  const coarse = useIsTouchDevice()
  const portalContainer = usePortalContainer()
  useNoPageZoom(coarse)
  return (
    <DialogPrimitive.Root open>
      <DialogPrimitive.Portal container={portalContainer}>
        <DialogPrimitive.Content
          aria-describedby={undefined}
          onEscapeKeyDown={(event) => event.preventDefault()}
          className="fixed inset-0 z-50 flex flex-col bg-background"
        >
          {coarse ? (
            <>
              <DialogPrimitive.Title className="sr-only">{title}</DialogPrimitive.Title>
              <span className="fixed top-[calc(env(safe-area-inset-top,0px)+0.5rem)] right-[max(0.5rem,env(safe-area-inset-right,0px))] z-20 rounded-lg bg-background/90">
                <Button
                  label={t('common.cancel')}
                  icon={<Icon icon={X} />}
                  isIconOnly
                  variant="secondary"
                  size="lg"
                  className="picsou-touch-hit"
                  onClick={onCancel}
                />
              </span>
            </>
          ) : (
            <div
              className="flex shrink-0 items-center justify-between gap-3 border-b border-border/60 px-3"
              style={{ height: HEADER_PX }}
            >
              {/* Two lines fit the bar: the instruction is read whole, and Cancel keeps its size. */}
              <DialogPrimitive.Title className="line-clamp-2 min-w-0 font-heading text-sm font-medium">{title}</DialogPrimitive.Title>
              <span className="shrink-0">
                <Button type="button" label={t('common.cancel')} variant="secondary" size="sm" onClick={onCancel} />
              </span>
            </div>
          )}
          <RemoteBrowserView processId={processId} wsPath={wsPath} />
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  )
}
