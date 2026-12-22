import '@testing-library/jest-dom/vitest'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useAuthStore } from '@/stores/auth-store'
import { useProfileStore } from '@/stores/profile-store'

type Listener = (event: { detail: { clean: boolean } }) => void

const { instances, FakeRFB } = vi.hoisted(() => {
  const instances: Array<InstanceType<typeof FakeRFB>> = []
  class FakeRFB {
    scaleViewport = false
    resizeSession = true
    focusOnClick = true
    sendKey = vi.fn()
    focus = vi.fn()
    _keyboard = { _allKeysUp: vi.fn() }
    _sendMouse = vi.fn()
    disconnect = vi.fn()
    listeners: Record<string, Listener[]> = {}
    target: HTMLElement
    url: string
    options: { shared?: boolean; wsProtocols?: string[] }
    constructor(target: HTMLElement, url: string, options: { shared?: boolean; wsProtocols?: string[] }) {
      this.target = target
      this.url = url
      this.options = options
      instances.push(this)
    }
    addEventListener(name: string, listener: Listener) {
      ;(this.listeners[name] ??= []).push(listener)
    }
    emit(name: string, detail = { clean: true }) {
      for (const listener of this.listeners[name] ?? []) listener({ detail })
    }
  }
  return { instances, FakeRFB }
})

vi.mock('@novnc/novnc', () => ({ default: FakeRFB }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

const { RemoteBrowserView } = await import('./RemoteBrowserView')

type ChangeListener = () => void
let coarsePointer = true
const pointerListeners = new Set<ChangeListener>()

function mockPointer(coarse: boolean) {
  coarsePointer = coarse
  pointerListeners.clear()
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: (query: string) => ({
      get matches() {
        return query === '(pointer: coarse)' ? coarsePointer : false
      },
      media: query,
      addEventListener: (_: string, listener: ChangeListener) => pointerListeners.add(listener),
      removeEventListener: (_: string, listener: ChangeListener) => pointerListeners.delete(listener),
    }),
  })
}

function setWindowSize(width: number, height: number) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: width })
  Object.defineProperty(window, 'innerHeight', { configurable: true, writable: true, value: height })
}

function resizeWindow(width: number, height: number) {
  setWindowSize(width, height)
  window.dispatchEvent(new Event('resize'))
}

function setVisibility(state: 'visible' | 'hidden') {
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => state })
  document.dispatchEvent(new Event('visibilitychange'))
}

function renderScreen() {
  return render(<RemoteBrowserView processId="abc123" wsPath="/api/amex/webview/view" />)
}

/** The phone layout with the keyboard bar open: what most tests need. */
function renderView() {
  const view = renderScreen()
  fireEvent.click(screen.getByLabelText('sync.remoteView.keyboardOpen'))
  return view
}

function last() {
  return instances[instances.length - 1]
}

describe('RemoteBrowserView', () => {
  beforeEach(() => {
    instances.length = 0
    vi.useFakeTimers()
    setVisibility('visible')
    mockPointer(true)
    setWindowSize(1024, 768)
    window.localStorage.clear()
  })

  afterEach(() => {
    cleanup()
    useAuthStore.getState().logout()
    useProfileStore.getState().reset()
    vi.useRealTimers()
    setVisibility('visible')
  })

  it('connects to the view socket with the binary subprotocol', () => {
    renderView()
    expect(instances).toHaveLength(1)
    expect(last().url).toBe('ws://localhost:3000/api/amex/webview/view/abc123')
    expect(last().options).toEqual({ shared: true, wsProtocols: ['binary'] })
    expect(last().scaleViewport).toBe(true)
    expect(last().resizeSession).toBe(true)
  })

  it('sends one keysym per typed character', () => {
    renderView()
    const input = screen.getByLabelText('sync.remoteView.input')
    for (const data of ['a', 'b']) {
      fireEvent(input, new InputEvent('beforeinput', { data, inputType: 'insertText', cancelable: true }))
    }
    expect(last().sendKey.mock.calls).toEqual([[0x61], [0x62]])
  })

  it('forwards what landed in the input when beforeinput was ignored', () => {
    renderView()
    const input = screen.getByLabelText('sync.remoteView.input') as HTMLInputElement
    fireEvent.input(input, { target: { value: 'é\u20ac' } })
    expect(last().sendKey.mock.calls).toEqual([[0xe9], [0x010020ac]])
    expect(input.value).toBe('')
  })

  it('sends Backspace for the ⌫ button', () => {
    renderView()
    fireEvent.click(screen.getByLabelText('sync.remoteView.backspace'))
    expect(last().sendKey.mock.calls).toEqual([[0xff08]])
  })

  it('sends Tab and Enter for ⇥ and ⏎', () => {
    renderView()
    fireEvent.click(screen.getByLabelText('sync.remoteView.tab'))
    fireEvent.click(screen.getByLabelText('sync.remoteView.enter'))
    expect(last().sendKey.mock.calls).toEqual([[0xff09], [0xff0d]])
  })

  it('does not take the focus away from the input when a button is pressed', () => {
    renderView()
    const button = screen.getByLabelText('sync.remoteView.tab')
    const event = new Event('pointerdown', { bubbles: true, cancelable: true })
    button.dispatchEvent(event)
    expect(event.defaultPrevented).toBe(true)
  })

  it('scrolls one tick per 60 px of vertical swipe and ignores a shorter drag', () => {
    renderView()
    const screenEl = screen.getByLabelText('sync.remoteView.screen')
    const touch = (clientY: number) => ({ touches: [{ clientY }] })
    fireEvent.touchStart(screenEl, touch(300))
    fireEvent.touchMove(screenEl, touch(260))
    expect(last()._sendMouse).not.toHaveBeenCalled()
    fireEvent.touchMove(screenEl, touch(230))
    fireEvent.touchEnd(screenEl)
    const masks = last()._sendMouse.mock.calls.map((call) => call[2])
    expect(masks).toEqual([16, 0])
  })

  it('disconnects when hidden and schedules no reconnect while hidden', () => {
    renderView()
    const first = last()
    first.emit('connect')
    setVisibility('hidden')
    expect(first.disconnect).toHaveBeenCalledTimes(1)
    act(() => first.emit('disconnect'))
    act(() => {
      vi.advanceTimersByTime(120_000)
    })
    expect(instances).toHaveLength(1)
  })

  it('reconnects once when visible again', () => {
    renderView()
    last().emit('connect')
    setVisibility('hidden')
    setVisibility('visible')
    expect(instances).toHaveLength(2)
    setVisibility('visible')
    expect(instances).toHaveLength(2)
  })

  it('backs off when the page keeps flipping between hidden and visible', () => {
    renderView()
    last().emit('connect')
    setVisibility('hidden')
    setVisibility('visible')
    expect(instances).toHaveLength(2)

    // The next returns are spaced 5000 ms, 10000 ms, then 20000 ms after the previous attempt.
    for (const [spacing, count] of [[5_000, 3], [10_000, 4], [20_000, 5]] as const) {
      setVisibility('hidden')
      setVisibility('visible')
      expect(instances).toHaveLength(count - 1)
      act(() => {
        vi.advanceTimersByTime(spacing - 1)
      })
      expect(instances).toHaveLength(count - 1)
      act(() => {
        vi.advanceTimersByTime(1)
      })
      expect(instances).toHaveLength(count)
    }
  })

  it('reconnects at once again after a quiet period', () => {
    renderView()
    for (let i = 0; i < 3; i += 1) {
      setVisibility('hidden')
      setVisibility('visible')
      act(() => {
        vi.advanceTimersByTime(40_000)
      })
    }
    const before = instances.length
    setVisibility('hidden')
    act(() => {
      vi.advanceTimersByTime(40_000)
    })
    setVisibility('visible')
    expect(instances).toHaveLength(before + 1)
  })

  it('does not open a delayed reconnect while the page is hidden again', () => {
    renderView()
    setVisibility('hidden')
    setVisibility('visible')
    setVisibility('hidden')
    setVisibility('visible')
    expect(instances).toHaveLength(2)
    setVisibility('hidden')
    act(() => {
      vi.advanceTimersByTime(120_000)
    })
    expect(instances).toHaveLength(2)
  })

  it('retries a lost connection after 5000 ms, then 10000 ms', () => {
    renderView()
    act(() => last().emit('disconnect', { clean: false }))
    act(() => {
      vi.advanceTimersByTime(4_999)
    })
    expect(instances).toHaveLength(1)
    act(() => {
      vi.advanceTimersByTime(1)
    })
    expect(instances).toHaveLength(2)

    act(() => last().emit('disconnect', { clean: false }))
    act(() => {
      vi.advanceTimersByTime(9_999)
    })
    expect(instances).toHaveLength(2)
    act(() => {
      vi.advanceTimersByTime(1)
    })
    expect(instances).toHaveLength(3)
  })

  it('caps the retry delay at 40000 ms', () => {
    renderView()
    const delays = [5_000, 10_000, 20_000, 40_000, 40_000]
    delays.forEach((delay, index) => {
      act(() => last().emit('disconnect', { clean: false }))
      act(() => {
        vi.advanceTimersByTime(delay - 1)
      })
      expect(instances).toHaveLength(index + 1)
      act(() => {
        vi.advanceTimersByTime(1)
      })
      expect(instances).toHaveLength(index + 2)
    })
  })

  it('restarts the backoff at 5000 ms after a successful connection', () => {
    renderView()
    act(() => last().emit('disconnect', { clean: false }))
    act(() => {
      vi.advanceTimersByTime(5_000)
    })
    last().emit('connect')
    act(() => last().emit('disconnect', { clean: false }))
    act(() => {
      vi.advanceTimersByTime(5_000)
    })
    expect(instances).toHaveLength(3)
  })

  it('disconnects the socket and stops retrying on unmount', () => {
    const view = renderView()
    const first = last()
    first.emit('connect')
    view.unmount()
    expect(first.disconnect).toHaveBeenCalledTimes(1)

    const second = renderView()
    act(() => last().emit('disconnect', { clean: false }))
    second.unmount()
    act(() => {
      vi.advanceTimersByTime(60_000)
    })
    expect(instances).toHaveLength(2)
  })

  describe('admin-managed profile', () => {
    it('carries ?memberId= on the socket URL when an admin views a managed member', () => {
      useAuthStore.getState().login({ username: 'a', role: 'ADMIN', memberId: 1, displayName: 'A' })
      useProfileStore.getState().setActiveMember(7)
      renderView()
      expect(last().url).toBe('ws://localhost:3000/api/amex/webview/view/abc123?memberId=7')
    })

    it('omits memberId for a non-admin with a stale activeMemberId', () => {
      useAuthStore.getState().login({ username: 'u', role: 'MEMBER', memberId: 1, displayName: 'U' })
      useProfileStore.getState().setActiveMember(7)
      renderView()
      expect(last().url).toBe('ws://localhost:3000/api/amex/webview/view/abc123')
    })
  })

  describe('touch swipe', () => {
    function mount() {
      renderView()
      const screenEl = screen.getByLabelText('sync.remoteView.screen')
      const canvas = document.createElement('canvas')
      screenEl.appendChild(canvas)
      const cancels: TouchEvent[] = []
      canvas.addEventListener('touchcancel', (event) => cancels.push(event as TouchEvent))
      return { screenEl, cancels }
    }
    const touches = (...ys: number[]) => ({
      touches: ys.map((clientY, identifier) => ({ clientY, identifier })),
      changedTouches: [{ clientY: ys[0], identifier: 0 }],
    })

    it('cancels the touch in noVNC once a drag becomes a swipe, so its gesture handler resets', () => {
      const { screenEl, cancels } = mount()
      fireEvent.touchStart(screenEl, touches(300))
      fireEvent.touchMove(screenEl, touches(260))
      expect(cancels).toHaveLength(0)
      fireEvent.touchMove(screenEl, touches(230))
      expect(cancels).toHaveLength(1)
      expect(cancels[0].touches).toHaveLength(0)
      fireEvent.touchMove(screenEl, touches(100))
      expect(cancels).toHaveLength(1)
      expect(last()._sendMouse.mock.calls.map((call) => call[2])).toEqual([16, 0, 16, 0])
    })

    it('handles touchcancel: the swipe state is reset and a later drag starts clean', () => {
      const { screenEl, cancels } = mount()
      fireEvent.touchStart(screenEl, touches(300))
      fireEvent.touchMove(screenEl, touches(230))
      expect(cancels).toHaveLength(1)
      fireEvent.touchCancel(screenEl, { touches: [], changedTouches: [{ clientY: 230, identifier: 0 }] })
      // After the cancel a move without a new start does nothing.
      fireEvent.touchMove(screenEl, touches(100))
      expect(last()._sendMouse).toHaveBeenCalledTimes(2)
      // A new swipe cancels noVNC again.
      fireEvent.touchStart(screenEl, touches(300))
      fireEvent.touchMove(screenEl, touches(230))
      expect(cancels).toHaveLength(2)
    })

    it('does not swipe with two fingers: the pinch stays noVNC\'s', () => {
      const { screenEl, cancels } = mount()
      fireEvent.touchStart(screenEl, touches(300))
      fireEvent.touchStart(screenEl, touches(300, 400))
      fireEvent.touchMove(screenEl, touches(100, 400))
      expect(cancels).toHaveLength(0)
      expect(last()._sendMouse).not.toHaveBeenCalled()
    })

    it('leaves a tap alone', () => {
      const { screenEl, cancels } = mount()
      fireEvent.touchStart(screenEl, touches(300))
      fireEvent.touchEnd(screenEl, { touches: [], changedTouches: [{ clientY: 300, identifier: 0 }] })
      expect(cancels).toHaveLength(0)
    })
  })

  describe('soft keyboard input', () => {
    function input() {
      renderView()
      return screen.getByLabelText('sync.remoteView.input') as HTMLInputElement
    }

    it('sends a non-cancelable beforeinput once, through onInput, not twice', () => {
      const el = input()
      const before = new InputEvent('beforeinput', { data: 'a', inputType: 'insertText', cancelable: false })
      fireEvent(el, before)
      el.value = 'a'
      fireEvent.input(el)
      expect(last().sendKey.mock.calls).toEqual([[0x61]])
    })

    it('leaves insertCompositionText to the composition path and sends the composed text once', () => {
      const el = input()
      fireEvent.compositionStart(el)
      fireEvent(el, new InputEvent('beforeinput', { data: 'é', inputType: 'insertCompositionText', cancelable: true, isComposing: true }))
      el.value = 'é'
      fireEvent.input(el, { isComposing: true })
      expect(last().sendKey).not.toHaveBeenCalled()
      fireEvent.compositionEnd(el)
      expect(last().sendKey.mock.calls).toEqual([[0xe9]])
      expect(el.value).toBe('')
    })

    it('keeps the text being composed in the field, and sends it once when Safari fires input after compositionend', () => {
      const el = input()
      fireEvent.compositionStart(el)
      fireEvent.input(el, { target: { value: 'ka' }, isComposing: true })
      // Still in the field after the render the change caused: the IME is editing it.
      expect(el.value).toBe('ka')
      expect(last().sendKey).not.toHaveBeenCalled()
      fireEvent.compositionEnd(el)
      fireEvent.input(el)
      expect(last().sendKey.mock.calls).toEqual([[0x6b], [0x61]])
      expect(el.value).toBe('')
    })

    it('does not send Enter while an IME composition is open, and sends it after', () => {
      const el = input()
      fireEvent.compositionStart(el)
      fireEvent.keyDown(el, { key: 'Enter', isComposing: true })
      expect(last().sendKey).not.toHaveBeenCalled()
      fireEvent.compositionEnd(el)
      fireEvent.keyDown(el, { key: 'Enter' })
      expect(last().sendKey.mock.calls).toEqual([[0xff0d]])
    })

    it('types a pasted text once through beforeinput when the event carries it', () => {
      const el = input()
      const event = new InputEvent('beforeinput', { data: 'ab', inputType: 'insertFromPaste', cancelable: true })
      fireEvent(el, event)
      expect(event.defaultPrevented).toBe(true)
      fireEvent.input(el)
      expect(last().sendKey.mock.calls).toEqual([[0x61], [0x62]])
    })

    it('does not cancel a paste that carries no data: the text lands in the input and onInput forwards it', () => {
      const el = input()
      const event = new InputEvent('beforeinput', { data: null, inputType: 'insertFromPaste', cancelable: true })
      fireEvent(el, event)
      expect(event.defaultPrevented).toBe(false)
      el.value = 'xy'
      fireEvent.input(el)
      expect(last().sendKey.mock.calls).toEqual([[0x78], [0x79]])
      expect(el.value).toBe('')
    })

    it('does not cancel an input type it does not handle', () => {
      const el = input()
      const event = new InputEvent('beforeinput', { data: null, inputType: 'deleteWordBackward', cancelable: true })
      fireEvent(el, event)
      expect(event.defaultPrevented).toBe(false)
    })

    it('still handles a cancelable insertText through beforeinput and leaves nothing for onInput', () => {
      const el = input()
      const event = new InputEvent('beforeinput', { data: 'z', inputType: 'insertText', cancelable: true })
      fireEvent(el, event)
      expect(event.defaultPrevented).toBe(true)
      fireEvent.input(el)
      expect(last().sendKey.mock.calls).toEqual([[0x7a]])
    })
  })

  describe('fine pointer (PC)', () => {
    beforeEach(() => mockPointer(false))

    it('shows the screen only: no keyboard button, no bar, no hint', () => {
      renderScreen()
      expect(screen.getByLabelText('sync.remoteView.screen')).toBeInTheDocument()
      expect(screen.queryByLabelText('sync.remoteView.keyboardOpen')).toBeNull()
      expect(screen.queryByLabelText('sync.remoteView.input')).toBeNull()
      expect(screen.queryByLabelText('sync.remoteView.backspace')).toBeNull()
      expect(screen.queryByText('sync.remoteView.hint')).toBeNull()
    })

    it('hands the keyboard to the canvas: focus on click and focus once connected', () => {
      renderScreen()
      expect(last().focusOnClick).toBe(true)
      expect(last().focus).not.toHaveBeenCalled()
      last().emit('connect')
      expect(last().focus).toHaveBeenCalledTimes(1)
    })

    describe('paste', () => {
      /** Stands in for noVNC's canvas: the element that has the keyboard, with noVNC's own listener on it. */
      function renderWithCanvas() {
        renderScreen()
        const canvas = document.createElement('canvas')
        const noVncKeydown = vi.fn()
        canvas.addEventListener('keydown', noVncKeydown)
        screen.getByLabelText('sync.remoteView.screen').appendChild(canvas)
        return { canvas, noVncKeydown }
      }

      function paste(target: Element, data: Record<string, string>) {
        const event = new Event('paste', { bubbles: true, cancelable: true })
        Object.defineProperty(event, 'clipboardData', { value: { getData: (type: string) => data[type] ?? '' } })
        target.dispatchEvent(event)
        return event
      }

      it('types a pasted string into the remote, each character in order', () => {
        const { canvas, noVncKeydown } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        expect(noVncKeydown).not.toHaveBeenCalled()
        expect(last()._keyboard._allKeysUp).toHaveBeenCalledTimes(1)
        const sink = document.activeElement as HTMLTextAreaElement
        expect(sink.tagName).toBe('TEXTAREA')

        const event = paste(sink, { 'text/plain': 'Ab9!\u00e9\u20acx' })

        expect(event.defaultPrevented).toBe(true)
        expect(last().sendKey.mock.calls).toEqual([[0x41], [0x62], [0x39], [0x21], [0xe9], [0x010020ac], [0x78]])
        expect(sink.value).toBe('')
        expect(last().focus).toHaveBeenCalledWith({ preventScroll: true })
      })

      it('sends a line break as Enter and a tab as Tab', () => {
        const { canvas } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        paste(document.activeElement as Element, { 'text/plain': 'a\tb\r\n' })
        expect(last().sendKey.mock.calls).toEqual([[0x61], [0xff09], [0x62], [0xff0d]])
      })

      it('types a paste the browser still sends to the canvas, once', () => {
        const { canvas } = renderWithCanvas()
        paste(canvas, { 'text/plain': 'ok' })
        expect(last().sendKey.mock.calls).toEqual([[0x6f], [0x6b]])
      })

      it('gives the keyboard back to the canvas when no paste comes', () => {
        const { canvas } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        expect(document.activeElement?.tagName).toBe('TEXTAREA')
        last().focus.mockClear()
        act(() => vi.advanceTimersByTime(299))
        expect(last().focus).not.toHaveBeenCalled()
        act(() => vi.advanceTimersByTime(1))
        expect(last().focus).toHaveBeenCalledWith({ preventScroll: true })
      })

      it('takes ⌘V on a Mac the same way', () => {
        const { canvas, noVncKeydown } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', metaKey: true })
        expect(noVncKeydown).not.toHaveBeenCalled()
        expect(last()._keyboard._allKeysUp).toHaveBeenCalledTimes(1)
        expect(document.activeElement?.tagName).toBe('TEXTAREA')
      })

      it('ignores a clipboard without text', () => {
        const { canvas } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        paste(document.activeElement as Element, { 'image/png': 'binary' })
        expect(last().sendKey).not.toHaveBeenCalled()
      })

      it('sends a key typed while the paste is awaited to the remote and keeps nothing', () => {
        const { canvas } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        const sink = document.activeElement as HTMLTextAreaElement
        last().focus.mockClear()

        expect(fireEvent.keyDown(sink, { key: 'Control', ctrlKey: true })).toBe(true)
        expect(fireEvent.keyDown(sink, { key: 'x' })).toBe(false)

        expect(last().sendKey.mock.calls).toEqual([[0x78]])
        expect(sink.value).toBe('')
        expect(last().focus).toHaveBeenCalledWith({ preventScroll: true })
        last().focus.mockClear()
        act(() => vi.advanceTimersByTime(300))
        expect(last().focus).not.toHaveBeenCalled()
      })

      it('sends Enter, Tab and Backspace typed while the paste is awaited, and an AltGr character', () => {
        const { canvas } = renderWithCanvas()
        for (const key of ['Enter', 'Tab', 'Backspace']) {
          fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
          fireEvent.keyDown(document.activeElement as Element, { key })
        }
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        fireEvent.keyDown(document.activeElement as Element, { key: '@', ctrlKey: true, altKey: true })
        expect(last().sendKey.mock.calls).toEqual([[0xff0d], [0xff09], [0xff08], [0x40]])
      })

      it('drops another shortcut typed while the paste is awaited, and gives the keyboard back', () => {
        const { canvas } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        last().focus.mockClear()
        fireEvent.keyDown(document.activeElement as Element, { key: 'a', ctrlKey: true })
        expect(last().sendKey).not.toHaveBeenCalled()
        expect(last().focus).toHaveBeenCalledWith({ preventScroll: true })
      })

      it('empties the textarea when text lands in it anyway', () => {
        const { canvas } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        const sink = document.activeElement as HTMLTextAreaElement
        sink.value = 'secret'
        fireEvent.input(sink)
        expect(sink.value).toBe('')
      })

      it('pastes once for a held Ctrl+V', () => {
        const { canvas, noVncKeydown } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        const sink = document.activeElement as HTMLTextAreaElement
        expect(fireEvent.keyDown(sink, { key: 'v', ctrlKey: true, repeat: true })).toBe(false)
        paste(sink, { 'text/plain': 'ok' })
        expect(fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true, repeat: true })).toBe(false)
        expect(noVncKeydown).not.toHaveBeenCalled()
        expect(last()._keyboard._allKeysUp).toHaveBeenCalledTimes(1)
        expect(last().sendKey.mock.calls).toEqual([[0x6f], [0x6b]])
      })

      it('restarts the wait on a second Ctrl+V instead of ending it early', () => {
        const { canvas } = renderWithCanvas()
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true })
        act(() => vi.advanceTimersByTime(200))
        fireEvent.keyDown(document.activeElement as Element, { key: 'v', ctrlKey: true })
        last().focus.mockClear()
        act(() => vi.advanceTimersByTime(299))
        expect(last().focus).not.toHaveBeenCalled()
        expect(document.activeElement?.tagName).toBe('TEXTAREA')
      })

      it('leaves every other key to noVNC', () => {
        const { canvas, noVncKeydown } = renderWithCanvas()
        canvas.focus()
        fireEvent.keyDown(canvas, { key: 'v' })
        fireEvent.keyDown(canvas, { key: 'c', ctrlKey: true })
        fireEvent.keyDown(canvas, { key: 'v', ctrlKey: true, altKey: true })
        expect(noVncKeydown).toHaveBeenCalledTimes(3)
        expect(last()._keyboard._allKeysUp).not.toHaveBeenCalled()
      })
    })

    it('sizes the screen to the window minus the title bar, nothing reserved below', () => {
      renderScreen()
      expect(screen.getByLabelText('sync.remoteView.screen')).toHaveStyle({ width: '1024px', height: `${768 - 56}px` })
    })

    it('follows a window resize once it settled, whatever changed', () => {
      renderScreen()
      const screenEl = screen.getByLabelText('sync.remoteView.screen')
      act(() => resizeWindow(1024, 500))
      act(() => {
        vi.advanceTimersByTime(299)
      })
      expect(screenEl).toHaveStyle({ height: `${768 - 56}px` })
      act(() => {
        vi.advanceTimersByTime(1)
      })
      expect(screenEl).toHaveStyle({ width: '1024px', height: `${500 - 56}px` })
      act(() => resizeWindow(1300, 500))
      act(() => {
        vi.advanceTimersByTime(300)
      })
      expect(screenEl).toHaveStyle({ width: '1300px', height: `${500 - 56}px` })
      expect(instances).toHaveLength(1)
    })

    it('measures the screen again when the pointer changes, as the title bar comes or goes', () => {
      renderScreen()
      const screenEl = screen.getByLabelText('sync.remoteView.screen')
      expect(screenEl).toHaveStyle({ height: `${768 - 56}px` })
      coarsePointer = true
      act(() => pointerListeners.forEach((listener) => listener()))
      expect(screenEl).toHaveStyle({ height: '768px' })
      expect(last().focusOnClick).toBe(false)
      coarsePointer = false
      act(() => pointerListeners.forEach((listener) => listener()))
      expect(screenEl).toHaveStyle({ height: `${768 - 56}px` })
      expect(last().focusOnClick).toBe(true)
      expect(instances).toHaveLength(1)
    })

    it('debounces a burst of resize events into one change', () => {
      renderScreen()
      const screenEl = screen.getByLabelText('sync.remoteView.screen')
      for (const width of [1000, 1100, 1200]) {
        act(() => resizeWindow(width, 768))
        act(() => {
          vi.advanceTimersByTime(200)
        })
        expect(screenEl).toHaveStyle({ width: '1024px' })
      }
      act(() => {
        vi.advanceTimersByTime(100)
      })
      expect(screenEl).toHaveStyle({ width: '1200px' })
    })
  })

  describe('coarse pointer (phone)', () => {
    it('shows the keyboard button, without the bar, then toggles the bar', () => {
      renderScreen()
      const toggle = screen.getByLabelText('sync.remoteView.keyboardOpen')
      expect(toggle).toHaveAttribute('aria-expanded', 'false')
      expect(screen.queryByLabelText('sync.remoteView.input')).toBeNull()
      expect(last().focusOnClick).toBe(false)
      last().emit('connect')
      expect(last().focus).not.toHaveBeenCalled()

      fireEvent.click(toggle)
      const input = screen.getByLabelText('sync.remoteView.input')
      expect(input).toHaveFocus()
      expect(screen.getByLabelText('sync.remoteView.keyboardClose')).toHaveAttribute('aria-expanded', 'true')
      for (const key of ['backspace', 'tab', 'enter']) {
        expect(screen.getByLabelText(`sync.remoteView.${key}`)).toBeInTheDocument()
      }
      expect(screen.queryByLabelText('sync.remoteView.scrollUp')).toBeNull()
      expect(screen.queryByLabelText('sync.remoteView.scrollDown')).toBeNull()

      fireEvent.click(screen.getByLabelText('sync.remoteView.keyboardClose'))
      expect(screen.queryByLabelText('sync.remoteView.input')).toBeNull()
    })

    it('opening and closing the bar never resizes or reconnects the session', () => {
      renderScreen()
      const screenEl = screen.getByLabelText('sync.remoteView.screen')
      const style = screenEl.getAttribute('style')
      fireEvent.click(screen.getByLabelText('sync.remoteView.keyboardOpen'))
      fireEvent.click(screen.getByLabelText('sync.remoteView.keyboardClose'))
      expect(screenEl.getAttribute('style')).toBe(style)
      expect(instances).toHaveLength(1)
    })

    it('ignores a height-only change (the soft keyboard)', () => {
      renderScreen()
      const screenEl = screen.getByLabelText('sync.remoteView.screen')
      act(() => resizeWindow(1024, 400))
      act(() => {
        vi.advanceTimersByTime(1_000)
      })
      expect(screenEl).toHaveStyle({ width: '1024px', height: `${768}px` })
      act(() => resizeWindow(1024, 768))
      act(() => {
        vi.advanceTimersByTime(1_000)
      })
      expect(screenEl).toHaveStyle({ height: `${768}px` })
      expect(instances).toHaveLength(1)
    })

    it('follows a width change (rotation) with the height read at that moment', () => {
      renderScreen()
      const screenEl = screen.getByLabelText('sync.remoteView.screen')
      act(() => resizeWindow(768, 1024))
      act(() => {
        vi.advanceTimersByTime(299)
      })
      expect(screenEl).toHaveStyle({ width: '1024px' })
      act(() => {
        vi.advanceTimersByTime(1)
      })
      expect(screenEl).toHaveStyle({ width: '768px', height: `${1024}px` })
      expect(instances).toHaveLength(1)
    })

    it('shows the hint once: dismissed, it stays away on the next mount', () => {
      const first = renderScreen()
      expect(screen.getByText('sync.remoteView.hint')).toBeInTheDocument()
      expect(window.localStorage.getItem('picsou-remote-view-hint-seen')).toBe('1')
      fireEvent.click(screen.getByLabelText('sync.remoteView.hintDismiss'))
      expect(screen.queryByText('sync.remoteView.hint')).toBeNull()
      first.unmount()
      renderScreen()
      expect(screen.queryByText('sync.remoteView.hint')).toBeNull()
    })

    it('rides the bar on top of the soft keyboard, from the first render', () => {
      const visual = Object.assign(new EventTarget(), { height: 468, offsetTop: 0 })
      Object.defineProperty(window, 'visualViewport', { configurable: true, value: visual })
      try {
        renderView()
        const bar = screen.getByLabelText('sync.remoteView.input').closest('.fixed') as HTMLElement
        expect(bar.style.bottom).toContain('300px')
        visual.height = 768
        act(() => {
          visual.dispatchEvent(new Event('resize'))
        })
        expect(bar.style.bottom).toContain(' 0px')
      } finally {
        Object.defineProperty(window, 'visualViewport', { configurable: true, value: undefined })
      }
    })

    it('keeps the status and the hint clear of the floating Cancel', () => {
      renderScreen()
      const overlay = screen.getByText('sync.remoteView.hint').closest('.absolute') as HTMLElement
      expect(overlay.style.right).toContain('3.5rem')
      expect(overlay.style.top).toContain('safe-area-inset-top')
    })

    it('keeps the keyboard button and a 44 px target for every control', () => {
      renderView()
      for (const label of ['keyboardClose', 'backspace', 'tab', 'enter']) {
        expect(screen.getByLabelText(`sync.remoteView.${label}`).className).toContain('picsou-touch-hit')
      }
    })
  })
})
