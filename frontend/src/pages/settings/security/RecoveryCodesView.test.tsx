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
  const setTimer = vi.spyOn(window, 'setTimeout')
  const clearTimer = vi.spyOn(window, 'clearTimeout')
  const { unmount } = render(<RecoveryCodesView title="Codes" codes={['example']} onSaved={vi.fn()} saveLabel="Done" />)
  const copy = screen.getByRole('button', { name: 'settings.mfaCopy' })
  await act(async () => { fireEvent.click(copy) })
  expect(writeText).toHaveBeenCalledWith('example')
  expect(copy.textContent).toBe('settings.mfaCopied')
  act(() => { vi.advanceTimersByTime(2000) })
  expect(copy.textContent).toBe('settings.mfaCopy')

  await act(async () => { fireEvent.click(copy) })
  // The feedback's own timer: the buttons' library schedules others of its own.
  const calls = setTimer.mock.calls.map(([, delay], index) => ({ delay, index }))
  const feedback = calls.filter(({ delay }) => delay === 2000).at(-1)!.index
  const feedbackTimer = setTimer.mock.results[feedback].value
  unmount()
  expect(clearTimer).toHaveBeenCalledWith(feedbackTimer)
})
