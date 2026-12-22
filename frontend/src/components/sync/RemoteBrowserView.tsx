import { useCallback, useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import RFB from '@novnc/novnc'
import { ArrowElbowDownLeft, ArrowLineRight, Backspace, Keyboard, X, type Icon } from '@phosphor-icons/react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Icon as AstryxIcon } from '@astryxdesign/core/Icon'
import { Spinner } from '@astryxdesign/core/Spinner'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { followWindow, remoteViewport } from '@/components/sync/remote-browser-viewport'
import { useIsTouchDevice } from '@/hooks/use-touch-device'
import { managedMemberId } from '@/lib/managed-member'

const KEY_BACKSPACE = 0xff08
const KEY_TAB = 0xff09
const KEY_ENTER = 0xff0d

const WHEEL_UP = 1 << 3
const WHEEL_DOWN = 1 << 4
const SWIPE_STEP_PX = 60

/** The window settles this long after its last resize before the remote screen follows it. */
const RESIZE_DEBOUNCE_MS = 300

/** Set once the phone hint was shown: it appears the first time only. */
const HINT_SEEN_KEY = 'picsou-remote-view-hint-seen'

function hintAlreadySeen(): boolean {
  try {
    return window.localStorage.getItem(HINT_SEEN_KEY) === '1'
  } catch {
    return false
  }
}

function rememberHintSeen() {
  try {
    window.localStorage.setItem(HINT_SEEN_KEY, '1')
  } catch {
    // Storage blocked: the hint comes back next time, which is harmless.
  }
}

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
  key: number
}

const CONTROL_BUTTONS: ControlButton[] = [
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
  for (const char of text.replace(/\r\n?/g, '\n')) {
    if (char === '\n') rfb?.sendKey(KEY_ENTER)
    else if (char === '\t') rfb?.sendKey(KEY_TAB)
    else rfb?.sendKey(keysym(char))
  }
}

/** The canvas takes the keyboard back this long after Ctrl+V if no paste came (an empty clipboard). */
const PASTE_FALLBACK_MS = 300

/** Clear of the floating Cancel a phone gets (`RemoteLoginDialog`): 44 px button, 0.5rem from the edge. */
const COARSE_OVERLAY_TOP = 'calc(env(safe-area-inset-top, 0px) + 0.75rem)'
const COARSE_OVERLAY_LEFT = 'max(0.75rem, env(safe-area-inset-left, 0px))'
const COARSE_OVERLAY_RIGHT = 'calc(max(0.5rem, env(safe-area-inset-right, 0px)) + 3.5rem)'

/** Held alone while the paste is awaited: they leave the textarea in place. */
const MODIFIER_KEYS = new Set(['Control', 'Meta', 'Shift', 'Alt', 'AltGraph'])

/** Keys without a character that a typist sends while the paste is awaited. */
const NAMED_KEYS: Record<string, number> = { Backspace: KEY_BACKSPACE, Tab: KEY_TAB, Enter: KEY_ENTER }

/** Ctrl+V, ⌘V on a Mac, with or without Shift. */
function isPasteShortcut(event: KeyboardEvent): boolean {
  return (event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === 'v'
}

/**
 * A remote browser shown with noVNC, usable with a mouse or a phone. The screen covers the
 * window under the title bar and the remote desktop follows its size (noVNC `resizeSession`).
 * The device is told by its pointer, not its width:
 * - fine pointer (PC): nothing but the screen; noVNC takes the keyboard and the wheel itself;
 * - coarse pointer (phone): a floating keyboard button opens a compact bar with a real text input
 *   that forwards the keys (a canvas cannot raise the soft keyboard reliably); swipes scroll the page.
 *
 * Connection rules, each fixing a bug seen on a real phone:
 * - the screen size only changes after the window settled, and on a phone only when its width
 *   changes (a rotation): a height-only change is the soft keyboard, and opening or closing the
 *   bar or the keyboard never resizes the remote session nor reconnects anything;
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
  const pasteRef = useRef<HTMLTextAreaElement>(null)
  const rfbRef = useRef<RFB | null>(null)
  const composing = useRef(false)
  const coarse = useIsTouchDevice()
  const [viewport, setViewport] = useState(remoteViewport)
  const viewportRef = useRef(viewport)
  const coarseRef = useRef(coarse)
  // The title bar comes or goes with the pointer type, without a resize event: the screen is measured again.
  const [measuredCoarse, setMeasuredCoarse] = useState(coarse)
  if (measuredCoarse !== coarse) {
    setMeasuredCoarse(coarse)
    setViewport(remoteViewport())
  }
  const [phase, setPhase] = useState<Phase>('connecting')
  const [barOpen, setBarOpen] = useState(false)
  const [hintDismissed, setHintDismissed] = useState(hintAlreadySeen)
  // Space the soft keyboard takes at the bottom of the window (the visual viewport shrinks, the layout does not).
  const [keyboardInset, setKeyboardInset] = useState(0)
  const showBar = coarse && barOpen
  const showHint = coarse && !hintDismissed
  // Only an IME composition stays in the field, while it is being edited; anything else is
  // forwarded at once and wiped, so the field reads empty.
  const [draft, setDraft] = useState('')

  useEffect(() => {
    viewportRef.current = viewport
  }, [viewport])

  const sendWheel = useCallback((bit: number) => {
    const rfb = rfbRef.current
    if (!rfb) return
    const x = Math.round(viewportRef.current.width / 2)
    const y = Math.round(viewportRef.current.height / 2)
    rfb._sendMouse(x, y, bit)
    rfb._sendMouse(x, y, 0)
  }, [])

  // The remote screen follows the window once it settled. noVNC watches the screen element and asks the
  // server for the new size (SetDesktopSize); the element only changes size here, so a soft keyboard that
  // shrinks the window height on a phone leaves the session alone.
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | null = null
    const settle = () => {
      timer = null
      setViewport((previous) => followWindow(previous, coarse))
    }
    const onWindowChange = () => {
      if (timer !== null) clearTimeout(timer)
      timer = setTimeout(settle, RESIZE_DEBOUNCE_MS)
    }
    window.addEventListener('resize', onWindowChange)
    window.addEventListener('orientationchange', onWindowChange)
    return () => {
      if (timer !== null) clearTimeout(timer)
      window.removeEventListener('resize', onWindowChange)
      window.removeEventListener('orientationchange', onWindowChange)
    }
  }, [coarse])

  // Pointer type can change while the view is open (a tablet docked to a mouse): the keyboard goes to the
  // canvas on a fine pointer, to the bar's input on a coarse one.
  useEffect(() => {
    coarseRef.current = coarse
    const rfb = rfbRef.current
    if (rfb) rfb.focusOnClick = !coarse
  }, [coarse])

  // Bottom inset of the keyboard, so the bar rides on top of it.
  useEffect(() => {
    const visual = window.visualViewport
    if (!coarse || !visual) return
    const update = () => setKeyboardInset(Math.max(0, Math.round(window.innerHeight - visual.height - visual.offsetTop)))
    update()
    visual.addEventListener('resize', update)
    visual.addEventListener('scroll', update)
    return () => {
      visual.removeEventListener('resize', update)
      visual.removeEventListener('scroll', update)
      setKeyboardInset(0)
    }
  }, [coarse])

  useEffect(() => {
    if (!showHint) return
    rememberHintSeen()
  }, [showHint])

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
      // The server resizes its desktop to the screen element (SetDesktopSize); scaling covers the
      // moments before it answers, or a server that refuses.
      rfb.scaleViewport = true
      rfb.resizeSession = true
      rfb.focusOnClick = !coarseRef.current
      rfbRef.current = rfb
      rfb.addEventListener('connect', () => {
        if (rfbRef.current !== rfb) return
        failures = 0
        setPhase('live')
        // A mouse and a physical keyboard: type straight into the remote page.
        if (!coarseRef.current) rfb.focus()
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
          sendWheel(dy > 0 ? WHEEL_DOWN : WHEEL_UP)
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
  }, [showBar])

  // PC paste. noVNC would send Ctrl+V to the remote Firefox, whose clipboard is empty: the shortcut is kept
  // from noVNC and the focus moves to a hidden textarea, an editable target every browser pastes into. Its
  // text is typed into the remote page, then the canvas takes the keyboard back. A browser that still pastes
  // on the canvas (Safari routes ⌘V through its Edit menu, later) is caught on the screen element. The
  // clipboard is read only on this paste, and the text goes nowhere else. A key typed while the textarea
  // waits for the paste is sent to the remote, never kept: the textarea always ends empty.
  useEffect(() => {
    const screen = screenRef.current
    const sink = pasteRef.current
    if (!screen || !sink) return
    let fallback: ReturnType<typeof setTimeout> | null = null
    const giveBack = () => {
      if (fallback !== null) clearTimeout(fallback)
      fallback = null
      sink.value = ''
      if (document.activeElement !== sink) return
      const rfb = rfbRef.current
      if (rfb) rfb.focus({ preventScroll: true })
      else sink.blur()
    }
    const onKeyDown = (event: KeyboardEvent) => {
      const rfb = rfbRef.current
      if (!rfb || !isPasteShortcut(event)) return
      event.stopPropagation()
      // A held Ctrl+V repeats: one paste per press, or a pasted password is typed again.
      if (event.repeat) {
        event.preventDefault()
        return
      }
      // Ctrl or ⌘ is already down on the remote: release it, or the pasted letters arrive as shortcuts.
      rfb._keyboard._allKeysUp()
      sink.focus({ preventScroll: true })
      awaitPaste()
    }
    const awaitPaste = () => {
      if (fallback !== null) clearTimeout(fallback)
      fallback = setTimeout(giveBack, PASTE_FALLBACK_MS)
    }
    const onSinkKeyDown = (event: KeyboardEvent) => {
      if (isPasteShortcut(event)) {
        if (event.repeat) event.preventDefault()
        else awaitPaste()
        return
      }
      if (MODIFIER_KEYS.has(event.key)) return
      event.preventDefault()
      const rfb = rfbRef.current
      const shortcut = (event.ctrlKey || event.metaKey) && !event.altKey
      if (!shortcut && [...event.key].length === 1) typeText(rfb, event.key)
      else if (!shortcut && event.key in NAMED_KEYS) rfb?.sendKey(NAMED_KEYS[event.key])
      giveBack()
    }
    const onPaste = (event: ClipboardEvent) => {
      event.preventDefault()
      const text = event.clipboardData?.getData('text/plain')
      if (text) typeText(rfbRef.current, text)
      giveBack()
    }
    screen.addEventListener('keydown', onKeyDown, true)
    screen.addEventListener('paste', onPaste)
    sink.addEventListener('keydown', onSinkKeyDown)
    sink.addEventListener('input', giveBack)
    sink.addEventListener('paste', onPaste)
    return () => {
      if (fallback !== null) clearTimeout(fallback)
      screen.removeEventListener('keydown', onKeyDown, true)
      screen.removeEventListener('paste', onPaste)
      sink.removeEventListener('keydown', onSinkKeyDown)
      sink.removeEventListener('input', giveBack)
      sink.removeEventListener('paste', onPaste)
    }
  }, [])

  const keepFocus = (event: React.PointerEvent) => event.preventDefault()
  const toggleBar = () => {
    if (barOpen) {
      setBarOpen(false)
      return
    }
    // Mounted synchronously so the focus still belongs to the tap: a phone only raises its keyboard then.
    flushSync(() => setBarOpen(true))
    inputRef.current?.focus()
  }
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

  return (
    <div className="relative min-h-0 flex-1">
      <div
        ref={screenRef}
        role="group"
        aria-label={t('sync.remoteView.screen')}
        className="touch-none overflow-hidden bg-black"
        style={{ width: viewport.width, height: viewport.height }}
      />
      <textarea ref={pasteRef} aria-hidden tabIndex={-1} autoComplete="off" spellCheck={false} className="sr-only" />
      {/* On a phone the dialog's floating Cancel sits top right: the status and the hint stay clear of it. */}
      <div
        className="pointer-events-none absolute inset-x-3 top-3 z-10 flex flex-col items-start gap-2"
        style={coarse ? { top: COARSE_OVERLAY_TOP, left: COARSE_OVERLAY_LEFT, right: COARSE_OVERLAY_RIGHT } : undefined}
      >
        {phase !== 'live' && (
          <span role="status" className="flex items-center gap-2 rounded-full bg-background px-3 py-1.5">
            <Spinner size="sm" />
            <Text type="supporting" color="secondary">
              {phase === 'retrying' ? t('sync.remoteView.reconnecting') : t('sync.remoteView.connecting')}
            </Text>
          </span>
        )}
        {showHint && (
          <div className="pointer-events-auto flex items-center gap-1 rounded-lg border border-border/60 bg-background/95 py-1 pl-3 pr-1">
            <Text type="supporting" color="secondary">{t('sync.remoteView.hint')}</Text>
            <Button
              label={t('sync.remoteView.hintDismiss')}
              icon={<AstryxIcon icon={X} />}
              isIconOnly
              variant="ghost"
              size="lg"
              className="picsou-touch-hit"
              onClick={() => setHintDismissed(true)}
            />
          </div>
        )}
      </div>
      {coarse && (
        <div
          className="pointer-events-none fixed inset-x-0 z-10 flex items-end gap-2 px-3"
          style={{
            bottom: `calc(env(safe-area-inset-bottom, 0px) + ${keyboardInset}px + 0.75rem)`,
            paddingLeft: 'max(0.75rem, env(safe-area-inset-left, 0px))',
            paddingRight: 'max(0.75rem, env(safe-area-inset-right, 0px))',
          }}
        >
          {showBar && (
            <div className="pointer-events-auto flex min-w-0 flex-1 items-center gap-2 rounded-xl border border-border/60 bg-background p-1.5">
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
                  className="picsou-touch-hit"
                  onPointerDown={keepFocus}
                  onClick={() => rfbRef.current?.sendKey(button.key)}
                />
              ))}
            </div>
          )}
          <Button
            label={t(showBar ? 'sync.remoteView.keyboardClose' : 'sync.remoteView.keyboardOpen')}
            icon={<AstryxIcon icon={showBar ? X : Keyboard} />}
            isIconOnly
            variant="primary"
            size="lg"
            className="picsou-touch-hit pointer-events-auto ml-auto shrink-0"
            aria-expanded={showBar}
            onPointerDown={keepFocus}
            onClick={toggleBar}
          />
        </div>
      )}
    </div>
  )
}
