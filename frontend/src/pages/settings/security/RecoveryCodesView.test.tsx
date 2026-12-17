import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { RecoveryCodesView } from './RecoveryCodesView'

vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it('clears the copy feedback timer when the recovery codes close', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  const writeText = vi.fn().mockResolvedValue(undefined)
  vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } })
  const { unmount } = render(<RecoveryCodesView codes={['example']} onSaved={vi.fn()} saveLabel="Done" />)
  const copy = screen.getByRole('button', { name: 'settings.mfaCopy' })
  await act(async () => { fireEvent.click(copy) })
  expect(writeText).toHaveBeenCalledWith('example')
  expect(copy.textContent).toBe('settings.mfaCopied')
  act(() => { vi.advanceTimersByTime(2000) })
  expect(copy.textContent).toBe('settings.mfaCopy')

  await act(async () => { fireEvent.click(copy) })
  unmount()
  expect(vi.getTimerCount()).toBe(0)
})
