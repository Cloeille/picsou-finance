import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act, render, waitFor } from '@testing-library/react'
import { HoldingLogo } from './HoldingLogo'
import { StubImage } from '@/test/stubImage'

const LOGO = 'https://coin-images.coingecko.com/coins/images/1/small/bitcoin.png'
const BROKEN = 'https://coin-images.coingecko.com/coins/images/1/small/broken.png'

beforeEach(() => {
  vi.stubGlobal('Image', StubImage)
})

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('HoldingLogo', () => {
  it('shows the image when the backend resolved one', async () => {
    const { container } = render(<HoldingLogo logoUrl={LOGO} ticker="BTC" />)

    await waitFor(() => {
      expect(container.querySelector('img')).toHaveAttribute('src', LOGO)
    })
    // The ticker is the alt text, so the asset is named whether or not the mark loads.
    expect(container.querySelector('img')).toHaveAttribute('alt', 'BTC')
  })

  it('names the image of an unlisted line by its name, never by its internal code', async () => {
    const { container } = render(
      <HoldingLogo logoUrl={LOGO} ticker="UNLISTED-0A1B2C3D4E5F6071" name="Acme Robotics" />,
    )

    await waitFor(() => {
      expect(container.querySelector('img')).toHaveAttribute('alt', 'Acme Robotics')
    })
  })

  it("shows the name's initials when there is no logo", () => {
    // A share whose mark was never stored. The caller renders the ticker as text beside this, so
    // the fallback must not repeat it.
    const { container } = render(<HoldingLogo logoUrl={null} ticker="ACME" name="Acme Global Fund" />)

    expect(container.querySelector('img')).not.toBeInTheDocument()
    expect(container.textContent).toBe('AG')
    expect(container.textContent).not.toContain('ACME')
  })

  it('keeps an empty disc when there is neither a logo nor a name', () => {
    // An exchange coin line: its only initials would be the ticker's, printed right beside it.
    const { container } = render(<HoldingLogo logoUrl={null} ticker="XYZ" />)

    expect(container.textContent).toBe('')
    expect(container.querySelector('[data-slot="avatar-fallback"]')).toBeInTheDocument()
  })

  it('keeps an empty disc when the name is blank', () => {
    const { container } = render(<HoldingLogo logoUrl={null} ticker="XYZ" name="   " />)

    expect(container.textContent).toBe('')
    expect(container.querySelector('[data-slot="avatar-fallback"]')).toBeInTheDocument()
  })

  it('keeps an empty disc when the name is only the ticker', () => {
    // A dividend without a known name: the backend fills the name with the ticker.
    const { container } = render(<HoldingLogo logoUrl={null} ticker="ACME" name="acme" />)

    expect(container.textContent).toBe('')
    expect(container.querySelector('[data-slot="avatar-fallback"]')).toBeInTheDocument()
  })

  it('shows bundled SVG marks for known crypto, currencies, and ETF issuers', async () => {
    const { container: c1 } = render(<HoldingLogo logoUrl={null} ticker="BTC" />)
    await waitFor(() => {
      expect(c1.querySelector('img')).toHaveAttribute('src', '/holdings/btc.svg')
    })

    const { container: c2 } = render(<HoldingLogo logoUrl={null} ticker="WPEA.PA" name="iShares MSCI World Swap PEA" />)
    await waitFor(() => {
      expect(c2.querySelector('img')).toHaveAttribute('src', '/holdings/ishares.svg')
    })

    const { container: c3 } = render(<HoldingLogo logoUrl={null} ticker="EUR" />)
    await waitFor(() => {
      expect(c3.querySelector('img')).toHaveAttribute('src', '/holdings/eur.svg')
    })
  })

  it('falls back to an empty mark when the image fails to load', async () => {
    const { container } = render(<HoldingLogo logoUrl={BROKEN} ticker="BTC" />)

    // Radix keeps a failed image mounted, so the component drops the src itself -- otherwise a
    // broken mark would sit there for the rest of the session.
    await waitFor(() => {
      expect(container.querySelector('img')).not.toBeInTheDocument()
    })
    expect(container.querySelector('[data-slot="avatar-fallback"]')).toBeInTheDocument()
  })

  it("shows the provider's bundled mark for a CORUM Life line without a logo", async () => {
    const { container } = render(<HoldingLogo logoUrl={null} ticker="CORUM-LIFE-EURO" name="Corum Euro" />)

    await waitFor(() => {
      expect(container.querySelector('img')).toHaveAttribute('src', '/providers/corum.svg')
    })
  })

  it('prefers the backend logo over the bundled prefix mark', async () => {
    const { container } = render(<HoldingLogo logoUrl={LOGO} ticker="CORUM-LIFE-EURO" />)

    await waitFor(() => {
      expect(container.querySelector('img')).toHaveAttribute('src', LOGO)
    })
  })

  it('keeps the ticker as the image alt text', async () => {
    const { container } = render(<HoldingLogo logoUrl={LOGO} ticker="GOOGL" />)

    await waitFor(() => {
      expect(container.querySelector('img')).toBeInTheDocument()
    })
    expect(container.querySelector('img')).toHaveAttribute('alt', 'GOOGL')
  })
})

describe('HoldingLogo with a stored share mark', () => {
  const LIGHT = '/api/instrument-logos/AAPL?v=1759400000'
  const DARK = '/api/instrument-logos/AAPL?v=1759400000&variant=dark'

  afterEach(() => {
    document.documentElement.classList.remove('dark')
  })

  it('loads the mark from Picsou itself', async () => {
    const { container } = render(<HoldingLogo logoUrl={LIGHT} ticker="AAPL" />)

    await waitFor(() => {
      expect(container.querySelector('img')).toHaveAttribute('src', LIGHT)
    })
  })

  it('uses the dark variant under the dark palette, and follows a theme switch', async () => {
    document.documentElement.classList.add('dark')
    const { container } = render(<HoldingLogo logoUrl={LIGHT} logoUrlDark={DARK} ticker="AAPL" />)

    await waitFor(() => {
      expect(container.querySelector('img')).toHaveAttribute('src', DARK)
    })

    act(() => {
      document.documentElement.classList.remove('dark')
    })
    await waitFor(() => {
      expect(container.querySelector('img')).toHaveAttribute('src', LIGHT)
    })
  })

  it('keeps the light mark under the dark palette when there is no dark variant', async () => {
    document.documentElement.classList.add('dark')
    const { container } = render(<HoldingLogo logoUrl={LIGHT} logoUrlDark={null} ticker="AAPL" />)

    await waitFor(() => {
      expect(container.querySelector('img')).toHaveAttribute('src', LIGHT)
    })
  })
})
