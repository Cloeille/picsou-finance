import '@testing-library/jest-dom/vitest'
import { render } from '@testing-library/react'
import { IconContext, TrendUp } from '@phosphor-icons/react'
import { describe, expect, it } from 'vitest'
import { ICON_DEFAULTS } from './icon-defaults'

describe('ICON_DEFAULTS', () => {
  it('hides decorative icons from assistive technology, as lucide-react did', () => {
    const { container } = render(
      <IconContext.Provider value={ICON_DEFAULTS}>
        <TrendUp />
      </IconContext.Provider>,
    )
    expect(container.querySelector('svg')).toHaveAttribute('aria-hidden', 'true')
  })

  it('draws a glyph given no size of its own at the size of its text', () => {
    // Without a width the svg filled its box: the home's to-do icons drew at 32 px in their circle.
    const { container } = render(
      <IconContext.Provider value={ICON_DEFAULTS}>
        <TrendUp />
      </IconContext.Provider>,
    )
    expect(container.querySelector('svg')).toHaveAttribute('width', '1em')
    expect(container.querySelector('svg')).toHaveAttribute('height', '1em')
  })

  it('lets an icon that must be announced opt back in', () => {
    const { container } = render(
      <IconContext.Provider value={ICON_DEFAULTS}>
        <TrendUp aria-hidden={false} alt="up" />
      </IconContext.Provider>,
    )
    expect(container.querySelector('svg')).toHaveAttribute('aria-hidden', 'false')
  })
})
