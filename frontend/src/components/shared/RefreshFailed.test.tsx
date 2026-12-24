import '@testing-library/jest-dom/vitest'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import { RefreshFailed } from './RefreshFailed'

it('starts one retry at a time, however often it is clicked', async () => {
  let end = () => {}
  const onRetry = vi.fn(() => new Promise<void>((resolve) => { end = resolve }))
  render(<RefreshFailed onRetry={onRetry} />)
  const button = () => screen.getByRole('button', { name: /common\.retry/ })
  fireEvent.click(button())
  fireEvent.click(button())
  expect(onRetry).toHaveBeenCalledTimes(1)
  await act(async () => end())
  fireEvent.click(button())
  expect(onRetry).toHaveBeenCalledTimes(2)
})
