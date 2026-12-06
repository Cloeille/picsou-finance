import '@testing-library/jest-dom/vitest'
import { act, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useDarkTheme } from './use-dark-theme'

function Probe({ id }: { id: string }) {
  const dark = useDarkTheme()
  return <span data-testid={id}>{dark ? 'dark' : 'light'}</span>
}

afterEach(() => {
  document.documentElement.classList.remove('dark')
  vi.unstubAllGlobals()
})

describe('useDarkTheme', () => {
  it('shares a single MutationObserver across all mounted consumers and disconnects on final unmount', () => {
    const instances: {
      callback: MutationCallback
      observe: ReturnType<typeof vi.fn>
      disconnect: ReturnType<typeof vi.fn>
    }[] = []

    class FakeMutationObserver {
      callback: MutationCallback
      observe = vi.fn()
      disconnect = vi.fn()
      constructor(callback: MutationCallback) {
        this.callback = callback
        instances.push(this)
      }
    }

    vi.stubGlobal('MutationObserver', FakeMutationObserver)

    const { rerender, unmount } = render(
      <>
        <Probe id="a" />
        <Probe id="b" />
        <Probe id="c" />
      </>,
    )

    expect(instances).toHaveLength(1)
    expect(instances[0].observe).toHaveBeenCalledTimes(1)
    expect(screen.getByTestId('a')).toHaveTextContent('light')
    expect(screen.getByTestId('b')).toHaveTextContent('light')
    expect(screen.getByTestId('c')).toHaveTextContent('light')

    act(() => {
      document.documentElement.classList.add('dark')
      instances[0].callback([], instances[0] as unknown as MutationObserver)
    })

    expect(screen.getByTestId('a')).toHaveTextContent('dark')
    expect(screen.getByTestId('b')).toHaveTextContent('dark')
    expect(screen.getByTestId('c')).toHaveTextContent('dark')

    // Unmounting two of three consumers keeps the shared observer active.
    rerender(<Probe id="a" />)
    expect(instances[0].disconnect).not.toHaveBeenCalled()

    // Unmounting the last consumer disconnects it.
    unmount()
    expect(instances[0].disconnect).toHaveBeenCalledTimes(1)
  })
})
