import '@testing-library/jest-dom/vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { HEADER_PX, remoteViewport } from '@/components/sync/remote-browser-viewport'

vi.mock('@/components/sync/RemoteBrowserView', () => ({
  RemoteBrowserView: () => <div data-testid="remote-screen" />,
}))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

const { RemoteLoginDialog } = await import('@/components/sync/RemoteLoginDialog')

function pointer(coarse: boolean) {
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    value: (query: string) => ({
      matches: coarse && query === '(pointer: coarse)',
      media: query,
      addEventListener: () => {},
      removeEventListener: () => {},
    }),
  })
}

function renderDialog(onCancel = vi.fn()) {
  render(<RemoteLoginDialog processId="p1" wsPath="/ws" title="Sign in below" onCancel={onCancel} />)
  return onCancel
}

afterEach(cleanup)

describe('RemoteLoginDialog', () => {
  it('shows a title bar on a PC and keeps its height out of the remote screen', () => {
    pointer(false)
    const onCancel = renderDialog()
    expect(screen.getByText('Sign in below')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    expect(onCancel).toHaveBeenCalledOnce()
    expect(remoteViewport().height).toBe(window.innerHeight - HEADER_PX)
  })

  it('caps the remote screen at the sidecar maximum on a very large window', () => {
    pointer(false)
    Object.defineProperty(document.documentElement, 'clientWidth', { configurable: true, value: 3840 })
    Object.defineProperty(document.documentElement, 'clientHeight', { configurable: true, value: 2160 })
    try {
      expect(remoteViewport()).toEqual({ width: 1920, height: 1200 })
    } finally {
      Object.defineProperty(document.documentElement, 'clientWidth', { configurable: true, value: 0 })
      Object.defineProperty(document.documentElement, 'clientHeight', { configurable: true, value: 0 })
    }
  })

  it('pins the page scale to 1 while open, keeps the other directives, and restores the meta on close', () => {
    pointer(true)
    const meta = document.createElement('meta')
    meta.name = 'viewport'
    meta.content = 'width=device-width, initial-scale=1.0, viewport-fit=cover'
    document.head.appendChild(meta)
    const { unmount } = render(
      <RemoteLoginDialog processId="p1" wsPath="/ws" title="Sign in below" onCancel={vi.fn()} />,
    )
    expect(meta.content).toBe('width=device-width, initial-scale=1.0, viewport-fit=cover, maximum-scale=1')
    unmount()
    expect(meta.content).toBe('width=device-width, initial-scale=1.0, viewport-fit=cover')
    meta.remove()
  })

  it('leaves the page zoom alone on a PC', () => {
    pointer(false)
    const meta = document.createElement('meta')
    meta.name = 'viewport'
    meta.content = 'width=device-width, initial-scale=1.0'
    document.head.appendChild(meta)
    const { unmount } = render(
      <RemoteLoginDialog processId="p1" wsPath="/ws" title="Sign in below" onCancel={vi.fn()} />,
    )
    expect(meta.content).toBe('width=device-width, initial-scale=1.0')
    unmount()
    meta.remove()
  })

  it('gives a phone the whole height: no visible band, a floating cancel button', () => {
    pointer(true)
    const onCancel = renderDialog()
    expect(screen.getByText('Sign in below')).toHaveClass('sr-only')
    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    expect(onCancel).toHaveBeenCalledOnce()
    expect(remoteViewport().height).toBe(window.innerHeight)
  })
})
