import { useCallback, useEffect, useRef, useState } from 'react'
import RFB from '@novnc/novnc'
import { ArrowElbowDownLeft, ArrowLineRight, Backspace, CaretDown, CaretUp, type Icon } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { remoteViewport } from '@/components/sync/remote-browser-viewport'

const KEY_BACKSPACE = 0xff08
const KEY_TAB = 0xff09
const KEY_ENTER = 0xff0d

const WHEEL_UP = 1 << 3
const WHEEL_DOWN = 1 << 4
const WHEEL_TICKS_PER_BUTTON = 1
const SWIPE_STEP_PX = 60

/** Xvnc blacklists a client that reconnects too fast: wait 5 s, doubling up to 40 s. */
const RECONNECT_BASE_MS = 5_000
const RECONNECT_MAX_MS = 40_000

interface ControlButton {
  id: string
  icon: Icon
  labelKey: string
  key?: number
  wheel?: number
}

const CONTROL_BUTTONS: ControlButton[] = [
  { id: 'up', icon: CaretUp, labelKey: 'sync.remoteView.scrollUp', wheel: WHEEL_UP },
  { id: 'down', icon: CaretDown, labelKey: 'sync.remoteView.scrollDown', wheel: WHEEL_DOWN },
  { id: 'backspace', icon: Backspace, labelKey: 'sync.remoteView.backspace', key: KEY_BACKSPACE },
  { id: 'tab', icon: ArrowLineRight, labelKey: 'sync.remoteView.tab', key: KEY_TAB },
  { id: 'enter', icon: ArrowElbowDownLeft, labelKey: 'sync.remoteView.enter', key: KEY_ENTER },
]

type Phase = 'connecting' | 'live' | 'retrying'

interface RemoteBrowserViewProps {
  processId: string
  /** WebSocket path the process id is appended to, e.g. `/api/amex/webview/view`. */
  wsPath: string
}

function keysym(char: string): number {
  const code = char.codePointAt(0) ?? 0
  return code < 0x100 ? code : 0x01000000 + code
}

function typeText(rfb: RFB | null, text: string) {
  for (const char of text) rfb?.sendKey(keysym(char))
}

/**
 * A remote browser shown with noVNC, usable with a phone: a real text input
 * forwards the keys (a canvas cannot raise the soft keyboard reliably), and
 * buttons and swipes scroll the page.
 *
 * Connection rules, each fixing a bug seen on a real phone:
 * - the canvas height is computed once, so the keyboard opening never resizes
 *   or reconnects anything;
 * - the socket is closed while the page is hidden (the phone suspends it when
 *   the user leaves for a mail or SMS app) and reopened once when it is back;
 * - retries back off and never run while the page is hidden.
 */
export function RemoteBrowserView({ processId, wsPath }: RemoteBrowserViewProps) {
  const { t } = useTranslation()
  const screenRef = useRef<HTMLDivElement>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const rfbRef = useRef<RFB | null>(null)
  const [viewport] = useState(remoteViewport)
  const [phase, setPhase] = useState<Phase>('connecting')

  const sendWheel = useCallback(
    (bit: number, ticks: number) => {
      const rfb = rfbRef.current
      if (!rfb) return
      const x = Math.round(viewport.width / 2)
      const y = Math.round(viewport.height / 2)
      for (let i = 0; i < ticks; i += 1) {
        rfb._sendMouse(x, y, bit)
        rfb._sendMouse(x, y, 0)
      }
    },
    [viewport],
  )

  useEffect(() => {
    const screen = screenRef.current
    if (!screen) return
    const scheme = window.location.protocol === 'https:' ? 'wss' : 'ws'
    const url = `${scheme}://${window.location.host}${wsPath}/${encodeURIComponent(processId)}`
    let retryTimer: ReturnType<typeof setTimeout> | null = null
    let failures = 0
    let disposed = false

    const clearRetry = () => {
      if (retryTimer !== null) clearTimeout(retryTimer)
      retryTimer = null
    }

    const connect = () => {
      const rfb = new RFB(screen, url, { shared: true, wsProtocols: ['binary'] })
      rfb.scaleViewport = true
      rfb.resizeSession = false
      rfb.focusOnClick = false
      rfbRef.current = rfb
      rfb.addEventListener('connect', () => {
        if (rfbRef.current !== rfb) return
        failures = 0
        setPhase('live')
      })
      rfb.addEventListener('disconnect', () => {
        // A stale socket (closed by us on hide) must not schedule anything.
        if (rfbRef.current !== rfb || disposed) return
        rfbRef.current = null
        if (document.visibilityState !== 'visible' || retryTimer !== null) return
        setPhase('retrying')
        const delay = Math.min(RECONNECT_MAX_MS, RECONNECT_BASE_MS * 2 ** failures)
        failures += 1
        retryTimer = setTimeout(() => {
          retryTimer = null
          setPhase('connecting')
          connect()
        }, delay)
      })
    }

    const onVisibility = () => {
      if (document.visibilityState === 'hidden') {
        clearRetry()
        const rfb = rfbRef.current
        rfbRef.current = null
        rfb?.disconnect()
      } else if (rfbRef.current === null && retryTimer === null) {
        setPhase('connecting')
        connect()
      }
    }

    // Swipe: a vertical drag on the canvas scrolls the remote page.
    let startY: number | null = null
    let swiping = false
    const onTouchStart = (event: TouchEvent) => {
      startY = event.touches[0].clientY
      swiping = false
    }
    const onTouchMove = (event: TouchEvent) => {
      if (startY === null) return
      const dy = startY - event.touches[0].clientY
      if (Math.abs(dy) > SWIPE_STEP_PX) {
        swiping = true
        sendWheel(dy > 0 ? WHEEL_DOWN : WHEEL_UP, 1)
        startY = event.touches[0].clientY
      }
      if (swiping) {
        event.preventDefault()
        event.stopPropagation()
      }
    }
    const onTouchEnd = (event: TouchEvent) => {
      if (swiping) {
        event.preventDefault()
        event.stopPropagation()
      }
      startY = null
    }
    const capture = { capture: true, passive: true } as const
    const captureActive = { capture: true, passive: false } as const
    screen.addEventListener('touchstart', onTouchStart, capture)
    screen.addEventListener('touchmove', onTouchMove, captureActive)
    screen.addEventListener('touchend', onTouchEnd, captureActive)

    document.addEventListener('visibilitychange', onVisibility)
    if (document.visibilityState === 'visible') connect()

    return () => {
      disposed = true
      clearRetry()
      document.removeEventListener('visibilitychange', onVisibility)
      screen.removeEventListener('touchstart', onTouchStart, capture)
      screen.removeEventListener('touchmove', onTouchMove, captureActive)
      screen.removeEventListener('touchend', onTouchEnd, captureActive)
      const rfb = rfbRef.current
      rfbRef.current = null
      rfb?.disconnect()
    }
  }, [processId, wsPath, sendWheel])

  // React's onBeforeInput is not the native event: listen to the real one,
  // the only one that tells a backspace or a line break on a soft keyboard.
  useEffect(() => {
    const input = inputRef.current
    if (!input) return
    const onBeforeInput = (event: InputEvent) => {
      event.preventDefault()
      const rfb = rfbRef.current
      if (event.inputType === 'deleteContentBackward') rfb?.sendKey(KEY_BACKSPACE)
      else if (event.inputType === 'insertLineBreak' || event.inputType === 'insertParagraph') rfb?.sendKey(KEY_ENTER)
      else if (event.data) typeText(rfb, event.data)
    }
    input.addEventListener('beforeinput', onBeforeInput)
    return () => input.removeEventListener('beforeinput', onBeforeInput)
  }, [])

  const keepFocus = (event: React.PointerEvent) => event.preventDefault()
  const onButton = (button: ControlButton) => {
    if (button.wheel !== undefined) sendWheel(button.wheel, WHEEL_TICKS_PER_BUTTON)
    else if (button.key !== undefined) rfbRef.current?.sendKey(button.key)
  }

  return (
    <div className="space-y-2">
      <div
        ref={screenRef}
        role="group"
        aria-label={t('sync.remoteView.screen')}
        className="w-full touch-none overflow-hidden bg-black"
        style={{ height: viewport.height }}
      />
      <div className="flex items-center gap-1.5 px-3">
        <Input
          ref={inputRef}
          type="text"
          className="flex-1 text-base"
          placeholder={t('sync.remoteView.placeholder')}
          aria-label={t('sync.remoteView.input')}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="off"
          spellCheck={false}
          enterKeyHint="send"
          onInput={(event) => {
            // Keyboards that ignore preventDefault on beforeinput: forward what landed, then clear.
            const input = event.currentTarget
            if (input.value) {
              typeText(rfbRef.current, input.value)
              input.value = ''
            }
          }}
          onKeyDown={(event) => {
            if (event.key === 'Enter') {
              event.preventDefault()
              rfbRef.current?.sendKey(KEY_ENTER)
            } else if (event.key === 'Backspace' && !event.currentTarget.value) {
              event.preventDefault()
              rfbRef.current?.sendKey(KEY_BACKSPACE)
            }
          }}
        />
        {CONTROL_BUTTONS.map((button) => (
          <Button
            key={button.id}
            type="button"
            variant="outline"
            size="icon"
            aria-label={t(button.labelKey)}
            onPointerDown={keepFocus}
            onClick={() => onButton(button)}
          >
            <button.icon aria-hidden />
          </Button>
        ))}
      </div>
      <p className="px-3 text-xs text-muted-foreground">{t('sync.remoteView.hint')}</p>
      {phase !== 'live' && (
        <p className="px-3 text-xs text-muted-foreground" role="status">
          {phase === 'retrying' ? t('sync.remoteView.reconnecting') : t('sync.remoteView.connecting')}
        </p>
      )}
    </div>
  )
}
