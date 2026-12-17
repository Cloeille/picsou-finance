import '@testing-library/jest-dom/vitest'
import { cloneElement } from 'react'
import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ValueTooltip } from './ValueChart'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'fr', language: 'fr' } }),
}))

describe('ValueTooltip', () => {
  it('keeps the series name when Recharts passes the hovered x as `label`', () => {
    const t = new Date(2026, 6, 1).getTime()
    // What Recharts does with `content`: clone it with its own props.
    render(cloneElement(<ValueTooltip seriesName="Patrimoine net" locale="fr-FR" />, {
      active: true,
      label: t,
      payload: [{ value: 277393.82, payload: { t } }],
    } as object))

    expect(screen.getByText('Patrimoine net')).toBeInTheDocument()
    expect(screen.getByText('01/07/2026')).toBeInTheDocument()
    expect(screen.queryByText(String(t))).not.toBeInTheDocument()
  })

  it('adds the hour on a curve over a day, whose points all share one date', () => {
    const t = new Date(2026, 11, 16, 14, 30).getTime()
    render(cloneElement(<ValueTooltip seriesName="Prix unitaire" locale="fr-FR" withTime />, {
      active: true,
      payload: [{ value: 880, payload: { t } }],
    } as object))
    expect(screen.getByText('16/12/2026 14:30')).toBeInTheDocument()
  })

  it("lists the plan under the amount, and the plan alone past the amount's last date", () => {
    const t = new Date(2027, 0, 1).getTime()
    const { unmount } = render(cloneElement(<ValueTooltip seriesName="Restant dû" planName="Prévu" locale="fr-FR" />, {
      active: true,
      payload: [
        { dataKey: 'total', value: 500, payload: { t, total: 500, plan: 450 } },
        { dataKey: 'plan', value: 450, payload: { t, total: 500, plan: 450 } },
      ],
    } as object))
    expect(screen.getByText('Restant dû')).toBeInTheDocument()
    expect(screen.getByText('Prévu')).toBeInTheDocument()
    unmount()

    render(cloneElement(<ValueTooltip seriesName="Restant dû" planName="Prévu" locale="fr-FR" />, {
      active: true,
      payload: [
        { dataKey: 'total', value: null, payload: { t, total: null, plan: 450 } },
        { dataKey: 'plan', value: 450, payload: { t, total: null, plan: 450 } },
      ],
    } as object))
    expect(screen.queryByText('Restant dû')).not.toBeInTheDocument()
    expect(screen.getByText('Prévu')).toBeInTheDocument()
    expect(screen.getByText('01/01/2027')).toBeInTheDocument()
  })
})
