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
})
