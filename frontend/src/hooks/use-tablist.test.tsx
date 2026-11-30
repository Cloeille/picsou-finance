import '@testing-library/jest-dom/vitest'
import { useState } from 'react'
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { useTablist } from './use-tablist'

type TabId = 'one' | 'two' | 'three'

interface HarnessProps {
  ids?: readonly TabId[]
  initial?: TabId
  orientation?: 'horizontal' | 'vertical'
}

function Harness({ ids = ['one', 'two', 'three'], initial = 'one', orientation = 'horizontal' }: HarnessProps) {
  const [active, setActive] = useState<TabId>(initial)
  const tablist = useTablist({ ids, activeId: active, onChange: setActive, orientation })
  return (
    <div>
      <div role="tablist" aria-orientation={orientation}>
        {ids.map((id, i) => (
          <button key={id} role="tab" type="button" {...tablist.getTabProps(id, i)}>{id}</button>
        ))}
      </div>
      <div {...tablist.getPanelProps()}>{`panel-${active}`}</div>
    </div>
  )
}

describe('useTablist', () => {
  it('supports roving tabIndex, arrow/Home/End navigation, and tabpanel wiring', () => {
    render(<Harness />)
    const tabs = screen.getAllByRole('tab')
    expect(tabs.map((el) => el.tabIndex)).toEqual([0, -1, -1])
    expect(tabs[0]).toHaveAttribute('aria-controls', screen.getByRole('tabpanel').id)
    expect(tabs[1]).not.toHaveAttribute('aria-controls')
    expect(screen.getByRole('tabpanel')).toHaveAttribute('tabindex', '0')
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', tabs[0].id)

    fireEvent.keyDown(tabs[0], { key: 'ArrowRight' })
    expect(tabs[1]).toHaveAttribute('aria-selected', 'true')
    expect(tabs[1]).toHaveFocus()
    expect(tabs.map((el) => el.tabIndex)).toEqual([-1, 0, -1])
    expect(screen.getByRole('tabpanel')).toHaveTextContent('panel-two')

    fireEvent.keyDown(tabs[1], { key: 'End' }); expect(tabs[2]).toHaveFocus()
    fireEvent.keyDown(tabs[2], { key: 'ArrowRight' }); expect(tabs[0]).toHaveFocus()
    fireEvent.keyDown(tabs[0], { key: 'ArrowLeft' }); expect(tabs[2]).toHaveFocus()
    fireEvent.keyDown(tabs[2], { key: 'Home' }); expect(tabs[0]).toHaveFocus()
  })

  it('uses ArrowDown/ArrowUp vertically and keeps first visible tab focusable when active is hidden', () => {
    render(<Harness ids={['two', 'three']} initial="one" orientation="vertical" />)
    const [two, three] = screen.getAllByRole('tab')
    expect([two.tabIndex, three.tabIndex]).toEqual([0, -1])
    fireEvent.keyDown(two, { key: 'ArrowDown' }); expect(three).toHaveFocus()
    fireEvent.keyDown(three, { key: 'ArrowUp' }); expect(two).toHaveFocus()
  })
})
