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

function setVisibility(state: 'visible' | 'hidden') {
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => state })
  document.dispatchEvent(new Event('visibilitychange'))
}

function renderView() {
  return render(<RemoteBrowserView processId="abc123" wsPath="/api/amex/webview/view" />)
}

function last() {
  return instances[instances.length - 1]
}

describe('RemoteBrowserView', () => {
  beforeEach(() => {
    instances.length = 0
    vi.useFakeTimers()
    setVisibility('visible')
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
    expect(last().resizeSession).toBe(false)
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

  it('scrolls down one wheel tick (button 5, pressed then released) per press', () => {
    renderView()
    fireEvent.click(screen.getByLabelText('sync.remoteView.scrollDown'))
    const calls = last()._sendMouse.mock.calls
    expect(calls).toHaveLength(2)
    expect(calls[0]).toEqual([window.innerWidth / 2, Math.round((window.innerHeight - 56 - 110) / 2), 16])
    expect(calls[1]).toEqual([window.innerWidth / 2, Math.round((window.innerHeight - 56 - 110) / 2), 0])
  })

  it('scrolls up with wheel button 4', () => {
    renderView()
    fireEvent.click(screen.getByLabelText('sync.remoteView.scrollUp'))
    const masks = last()._sendMouse.mock.calls.map((call) => call[2])
    expect(masks).toEqual([8, 0])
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

  it('shows the hint about fetching the code in another app', () => {
    renderView()
    expect(screen.getByText('sync.remoteView.hint')).toBeInTheDocument()
  })
})
