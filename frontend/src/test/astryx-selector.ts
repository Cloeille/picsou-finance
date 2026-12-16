import { act, fireEvent, waitFor, within } from '@testing-library/react'
import { expect } from 'vitest'

/**
 * Opens an Astryx Selector and clicks one of its options. The trigger names the list it controls
 * (`aria-controls`) only once open, so it is read again after the click: pass a function that
 * finds it, not the element found before.
 */
export async function chooseSelectorOption(trigger: () => HTMLElement, option: string | RegExp) {
  const listbox = await openSelector(trigger)
  const choice = await within(listbox).findByRole('option', { name: option })
  await act(async () => {
    fireEvent.click(choice)
  })
}

/** Opens an Astryx Selector and returns its list, to read the options it offers. */
export async function openSelector(trigger: () => HTMLElement): Promise<HTMLElement> {
  fireEvent.click(trigger())
  return waitFor(() => {
    const list = document.getElementById(trigger().getAttribute('aria-controls') ?? '')
    expect(list).not.toBeNull()
    return list as HTMLElement
  })
}
