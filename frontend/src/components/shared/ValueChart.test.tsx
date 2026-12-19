import '@testing-library/jest-dom/vitest'
import { cloneElement } from 'react'
import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ValueChart, ValueTooltip } from './ValueChart'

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
  it("shows a goal's pace once where it meets the balance, and alone past today", () => {
    const today = new Date(2026, 7, 19).getTime()
    const { unmount } = render(cloneElement(<ValueTooltip seriesName="Sur les comptes" forecastName="Au rythme actuel" locale="fr-FR" />, {
      active: true,
      payload: [
        { dataKey: 'total', value: 5000, payload: { t: today, total: 5000, forecast: 5000 } },
        { dataKey: 'forecast', value: 5000, payload: { t: today, total: 5000, forecast: 5000 } },
      ],
    } as object))
    expect(screen.getByText('Sur les comptes')).toBeInTheDocument()
    expect(screen.queryByText('Au rythme actuel')).not.toBeInTheDocument()
    unmount()

    const deadline = new Date(2027, 11, 31).getTime()
    render(cloneElement(<ValueTooltip seriesName="Sur les comptes" forecastName="Au rythme actuel" locale="fr-FR" />, {
      active: true,
      payload: [
        { dataKey: 'total', value: null, payload: { t: deadline, total: null, forecast: 17000 } },
        { dataKey: 'forecast', value: 17000, payload: { t: deadline, total: null, forecast: 17000 } },
      ],
    } as object))
    expect(screen.queryByText('Sur les comptes')).not.toBeInTheDocument()
    expect(screen.getByText('Au rythme actuel')).toBeInTheDocument()
    expect(screen.getByText('31/12/2027')).toBeInTheDocument()
  })
})

describe('ValueChart', () => {
  const points = [
    { t: new Date(2026, 0, 31).getTime(), total: 4000 },
    { t: new Date(2026, 7, 19).getTime(), total: 5000, forecast: 5000 },
    { t: new Date(2027, 11, 31).getTime(), total: null, forecast: 17000 },
  ]

  it('names the balance, the pace and the target in a legend, since dashes alone tell them apart', () => {
    render(<ValueChart points={points} label="Sur les comptes" forecastLabel="Au rythme actuel" level={{ value: 20000, label: 'Cible de 20 000' }} />)

    expect(screen.getByText('Sur les comptes')).toBeInTheDocument()
    expect(screen.getByText('Au rythme actuel')).toBeInTheDocument()
    expect(screen.getByText('Cible de 20 000')).toBeInTheDocument()
  })

  it('has no legend for one curve alone', () => {
    render(<ValueChart points={points.slice(0, 2)} label="Sur les comptes" />)

    expect(screen.queryByText('Sur les comptes')).not.toBeInTheDocument()
  })
})
