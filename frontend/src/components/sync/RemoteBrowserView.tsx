import { useCallback, useEffect, useRef, useState } from 'react'
import RFB from '@novnc/novnc'
import { ArrowElbowDownLeft, ArrowLineRight, Backspace, CaretDown, CaretUp, type Icon } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon as AstryxIcon } from '@astryxdesign/core/Icon'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { remoteViewport } from '@/components/sync/remote-browser-viewport'
import { managedMemberId } from '@/lib/managed-member'

const KEY_BACKSPACE = 0xff08
const KEY_TAB = 0xff09
const KEY_ENTER = 0xff0d

const WHEEL_UP = 1 << 3
const WHEEL_DOWN = 1 << 4
const WHEEL_TICKS_PER_BUTTON = 1
const SWIPE_STEP_PX = 60

/**
 * Xvnc blacklists a client that reconnects too fast: wait 5 s, doubling up to 40 s. The backend also
 * rate-limits the view socket per IP (30 per 15 min), so a tab switched back and forth shares the same backoff.
 */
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
 *   the user leaves for a mail or SMS app) and reopened when it is back: at once
 *   the first time, then through the same backoff as retries when the page keeps
 *   flipping, so repeated tab switches do not spend the backend's WebSocket rate limit;
 * - retries back off and never run while the page is hidden.
 */
export function RemoteBrowserView({ processId, wsPath }: RemoteBrowserViewProps) {
  const { t } = useTranslation()
  const screenRef = useRef<HTMLDivElement>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const rfbRef = useRef<RFB | null>(null)
  const composing = useRef(false)
  const [viewport] = useState(remoteViewport)
  const [phase, setPhase] = useState<Phase>('connecting')
  // Only an IME composition stays in the field, while it is being edited; anything else is
  // forwarded at once and wiped, so the field reads empty.
  const [draft, setDraft] = useState('')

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
    // The attempt of an admin-managed profile is registered under that member: the relay needs it, as the REST calls do.
    const memberId = managedMemberId()
    const query = memberId === null ? '' : `?memberId=${encodeURIComponent(String(memberId))}`
    const url = `${scheme}://${window.location.host}${wsPath}/${encodeURIComponent(processId)}${query}`
    let retryTimer: ReturnType<typeof setTimeout> | null = null
    let failures = 0
    // Visibility reconnects since the last quiet period: the first is immediate, the next ones back off.
    let flaps = 0
    let lastAttemptAt = Number.NEGATIVE_INFINITY
    let disposed = false

    const clearRetry = () => {
      if (retryTimer !== null) clearTimeout(retryTimer)
      retryTimer = null
    }

    const connect = () => {
      lastAttemptAt = Date.now()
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
        const delay = Math.min(RECONNECT_MAX_MS, RECONNECT_BASE_MS * 2 ** failures)
        failures += 1
        scheduleConnect(delay)
      })
    }

    const scheduleConnect = (delay: number) => {
      setPhase('retrying')
      retryTimer = setTimeout(() => {
        retryTimer = null
        setPhase('connecting')
        connect()
      }, delay)
    }

    const onVisibility = () => {
      if (document.visibilityState === 'hidden') {
        clearRetry()
        const rfb = rfbRef.current
        rfbRef.current = null
        rfb?.disconnect()
      } else if (rfbRef.current === null && retryTimer === null) {
        const now = Date.now()
        if (now - lastAttemptAt >= RECONNECT_MAX_MS) flaps = 0
        const spacing = flaps === 0 ? 0 : Math.min(RECONNECT_MAX_MS, RECONNECT_BASE_MS * 2 ** (flaps - 1))
        flaps += 1
        const wait = Math.max(0, lastAttemptAt + spacing - now)
        if (wait === 0) {
          setPhase('connecting')
          connect()
        } else {
          scheduleConnect(wait)
        }
      }
    }

    // Swipe: a vertical drag on the canvas scrolls the remote page. Taps and multi-touch
    // gestures still belong to noVNC; once a drag turns into a swipe, noVNC's gesture
    // handler is told the touch was cancelled so it forgets it, and the swipe is ours.
    let startY: number | null = null
    let swiping = false
    let forwardingCancel = false
    const cancelNoVncGesture = (event: TouchEvent) => {
      // Same touch identifiers as the ones noVNC saw start: its handler drops them and resets.
      const canvas = screen.querySelector('canvas') ?? screen
      forwardingCancel = true
      try {
        canvas.dispatchEvent(
          new TouchEvent('touchcancel', {
            bubbles: false,
            cancelable: true,
            touches: [],
            targetTouches: [],
            changedTouches: Array.from(event.changedTouches),
          }),
        )
      } finally {
        forwardingCancel = false
      }
    }
    const onTouchStart = (event: TouchEvent) => {
      if (event.touches.length === 1) {
        startY = event.touches[0].clientY
      } else {
        // A second finger: a pinch or a two-finger gesture, not a swipe.
        startY = null
      }
      swiping = false
    }
    const onTouchMove = (event: TouchEvent) => {
      if (startY === null || event.touches.length !== 1) return
      const dy = startY - event.touches[0].clientY
      if (!swiping && Math.abs(dy) > SWIPE_STEP_PX) {
        swiping = true
        cancelNoVncGesture(event)
      }
      if (swiping) {
        if (Math.abs(dy) > SWIPE_STEP_PX) {
          sendWheel(dy > 0 ? WHEEL_DOWN : WHEEL_UP, 1)
          startY = event.touches[0].clientY
        }
        event.preventDefault()
        event.stopPropagation()
      }
    }
    const onTouchEnd = (event: TouchEvent) => {
      // Our own touchcancel to noVNC passes through this capture listener too.
      if (forwardingCancel) return
      if (swiping) {
        event.preventDefault()
        event.stopPropagation()
      }
      if (event.touches.length === 0) {
        startY = null
        swiping = false
      }
    }
    const capture = { capture: true, passive: true } as const
    const captureActive = { capture: true, passive: false } as const
    screen.addEventListener('touchstart', onTouchStart, capture)
    screen.addEventListener('touchmove', onTouchMove, captureActive)
    screen.addEventListener('touchend', onTouchEnd, captureActive)
    screen.addEventListener('touchcancel', onTouchEnd, captureActive)

    document.addEventListener('visibilitychange', onVisibility)
    if (document.visibilityState === 'visible') connect()

    return () => {
      disposed = true
      clearRetry()
      document.removeEventListener('visibilitychange', onVisibility)
      screen.removeEventListener('touchstart', onTouchStart, capture)
      screen.removeEventListener('touchmove', onTouchMove, captureActive)
      screen.removeEventListener('touchend', onTouchEnd, captureActive)
      screen.removeEventListener('touchcancel', onTouchEnd, captureActive)
      const rfb = rfbRef.current
      rfbRef.current = null
      rfb?.disconnect()
    }
  }, [processId, wsPath, sendWheel])

  // React's onBeforeInput is not the native event: listen to the real one,
  // the only one that tells a backspace or a line break on a soft keyboard.
  // Only a cancelable, non-composing event a branch handles is consumed here (preventDefault keeps the
  // character out of the input, so `onInput` has nothing to forward). A non-cancelable
  // event, or IME composition, lands in the input and is forwarded once, by `onInput`.
  useEffect(() => {
    const input = inputRef.current
    if (!input) return
    const onBeforeInput = (event: InputEvent) => {
      if (!event.cancelable || event.isComposing || event.inputType === 'insertCompositionText') return
      const rfb = rfbRef.current
      // Cancel only what a branch handles; anything else lands in the input and `onInput` forwards it.
      if (event.inputType === 'deleteContentBackward') rfb?.sendKey(KEY_BACKSPACE)
      else if (event.inputType === 'insertLineBreak' || event.inputType === 'insertParagraph') rfb?.sendKey(KEY_ENTER)
      else if (event.data) typeText(rfb, event.data)
      else return
      event.preventDefault()
    }
    input.addEventListener('beforeinput', onBeforeInput)
    return () => input.removeEventListener('beforeinput', onBeforeInput)
  }, [])

  const keepFocus = (event: React.PointerEvent) => event.preventDefault()
  /**
   * Sends what the field holds to the remote page and empties it, so nothing is sent twice. The
   * field is wiped at once, not at the next render: a second input event (or the one Safari fires
   * after compositionend) must find it empty.
   */
  const forwardLanded = () => {
    const input = inputRef.current
    if (input?.value) {
      typeText(rfbRef.current, input.value)
      input.value = ''
    }
    setDraft('')
  }
  const onButton = (button: ControlButton) => {
    if (button.wheel !== undefined) sendWheel(button.wheel, WHEEL_TICKS_PER_BUTTON)
    else if (button.key !== undefined) rfbRef.current?.sendKey(button.key)
  }

  return (
    <div className="flex flex-col gap-2">
      <div className="relative">
        <div
          ref={screenRef}
          role="group"
          aria-label={t('sync.remoteView.screen')}
          className="w-full touch-none overflow-hidden bg-black"
          style={{ height: viewport.height }}
        />
        {/* While there is no picture the black screen says why, over itself: the bar below has a
            fixed height (INPUT_BAR_PX), counted once to size the screen, with no room for a line. */}
        {phase !== 'live' && (
          <div className="pointer-events-none absolute inset-0 flex items-center justify-center p-4">
            <span role="status" className="flex items-center gap-2 rounded-full bg-background px-3 py-1.5">
              <Spinner size="sm" />
              <Text type="supporting" color="secondary">
                {phase === 'retrying' ? t('sync.remoteView.reconnecting') : t('sync.remoteView.connecting')}
              </Text>
            </span>
          </div>
        )}
      </div>
      {/* The large size: these keys are tapped often, with a thumb, while the keyboard is open. */}
      <div className="flex items-end gap-1 px-3">
        <TextInput
          ref={inputRef}
          size="lg"
          label={t('sync.remoteView.input')}
          isLabelHidden
          placeholder={t('sync.remoteView.placeholder')}
          autoComplete="off"
          autoCapitalize="off"
          hasAutoCorrect={false}
          hasSpellCheck={false}
          enterKeyHint="send"
          containerClassName="min-w-0 flex-1"
          value={draft}
          // The field's value follows the DOM only while an IME composes, so a render never
          // wipes text the IME is still editing.
          onChange={(value) => {
            if (composing.current) setDraft(value)
          }}
          // The raw input event, which React fires whatever its value tracker thinks: what landed
          // in the field (non-cancelable beforeinput) is forwarded once, then cleared. While a
          // composition is open the text is still being edited: it goes at compositionend.
          onInput={() => {
            if (!composing.current) forwardLanded()
          }}
          onCompositionStart={() => {
            composing.current = true
          }}
          onCompositionEnd={() => {
            composing.current = false
            forwardLanded()
          }}
          onKeyDown={(event) => {
            // Enter or Backspace inside an IME composition edits the candidate, not the remote page:
            // forwarding Enter there would submit the form before the composed text is sent.
            if (composing.current || event.nativeEvent.isComposing) return
            if (event.key === 'Enter') {
              event.preventDefault()
              rfbRef.current?.sendKey(KEY_ENTER)
            } else if (event.key === 'Backspace' && !event.currentTarget.value) {
              event.preventDefault()
              rfbRef.current?.sendKey(KEY_BACKSPACE)
            }
          }}
        />
        {/* Pressing a key must not take the focus from the field: the phone keyboard would close. */}
        {CONTROL_BUTTONS.map((button) => (
          <Button
            key={button.id}
            label={t(button.labelKey)}
            icon={<AstryxIcon icon={button.icon} />}
            isIconOnly
            variant="secondary"
            size="lg"
            onPointerDown={keepFocus}
            onClick={() => onButton(button)}
          />
        ))}
      </div>
      <div className="px-3">
        <Text type="supporting" color="secondary">{t('sync.remoteView.hint')}</Text>
      </div>
    </div>
  )
}
