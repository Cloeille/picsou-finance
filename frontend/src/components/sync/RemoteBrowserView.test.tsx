import '@testing-library/jest-dom/vitest'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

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

  it('shows the hint about fetching the code in another app', () => {
    renderView()
    expect(screen.getByText('sync.remoteView.hint')).toBeInTheDocument()
  })
})
