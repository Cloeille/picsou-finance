import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { X } from '@phosphor-icons/react'
import { Button } from '@/components/ui/button'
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

/**
 * Resets a page zoom while the remote screen is open. iOS keeps the zoom it applied on a focused
 * small input, which pushes the floating controls off screen; changing the viewport meta to
 * `maximum-scale=1` brings the page back to scale 1 and stops further auto-zoom. Restored on close.
 */
function useNoPageZoom() {
  useEffect(() => {
    const meta = document.querySelector<HTMLMetaElement>('meta[name="viewport"]')
    if (!meta) return
    const previous = meta.content
    meta.content = 'width=device-width, initial-scale=1, maximum-scale=1'
    return () => {
      meta.content = previous
    }
  }, [])
}

/**
 * The sidecar's Firefox, drawn full window over a WebSocket (Docker and server installs).
 * A PC gets a title bar; a phone gets the whole height and a floating cancel button, so no band
 * hides the remote page. A nested Radix dialog, so it stacks on the "Add account" dialog's focus trap,
 * drawn inside that dialog because the page behind it is inert.
 */
export function RemoteLoginDialog({ processId, wsPath, title, onCancel }: RemoteLoginDialogProps) {
  const { t } = useTranslation()
  const coarse = useIsTouchDevice()
  const portalContainer = usePortalContainer()
  useNoPageZoom()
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
              <Button
                type="button"
                variant="outline"
                size="icon-lg"
                aria-label={t('common.cancel')}
                onClick={onCancel}
                className="fixed z-20 bg-background/90"
                style={{
                  top: 'calc(env(safe-area-inset-top, 0px) + 0.5rem)',
                  right: 'max(0.5rem, env(safe-area-inset-right, 0px))',
                }}
              >
                <X aria-hidden />
              </Button>
            </>
          ) : (
            <div
              className="flex shrink-0 items-center justify-between gap-3 border-b border-border/60 px-3"
              style={{ height: HEADER_PX }}
            >
              <DialogPrimitive.Title className="truncate font-heading text-sm font-medium">{title}</DialogPrimitive.Title>
              <Button type="button" variant="outline" size="sm" onClick={onCancel}>
                {t('common.cancel')}
              </Button>
            </div>
          )}
          <RemoteBrowserView processId={processId} wsPath={wsPath} />
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  )
}
