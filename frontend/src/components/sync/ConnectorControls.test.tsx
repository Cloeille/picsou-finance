import '@testing-library/jest-dom/vitest'
import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { ConnectorNote, ConnectorStatus } from './ConnectorControls'

describe('ConnectorStatus', () => {
  it('draws nothing when there is no session, scope or sync line, so no blank band opens above the form', () => {
    const syncing = false
    const { container } = render(
      <ConnectorStatus connected={false} activeLabel="Connected">
        {syncing && <ConnectorNote>Syncing</ConnectorNote>}
      </ConnectorStatus>,
    )
    expect(container).toBeEmptyDOMElement()
  })

  it('names an open session, and a sync line without one', () => {
    const { rerender } = render(<ConnectorStatus connected activeLabel="Connected" />)
    expect(screen.getByText('Connected')).toBeInTheDocument()

    rerender(
      <ConnectorStatus connected={false} activeLabel="Connected">
        <ConnectorNote>Last sync: today</ConnectorNote>
      </ConnectorStatus>,
    )
    expect(screen.queryByText('Connected')).not.toBeInTheDocument()
    expect(screen.getByText('Last sync: today')).toBeInTheDocument()
  })
})
