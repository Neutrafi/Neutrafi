import { fireEvent, render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { STEP_INDEX } from '@/lib/survey'
import { SurveyPhases } from './SurveyPhases'

describe('SurveyPhases', () => {
  it('shows the current phase with its place and makes finished phases buttons', () => {
    const onSelect = vi.fn()
    render(<SurveyPhases stepIndex={STEP_INDEX.measure} onSelect={onSelect} />)

    const measure = screen.getByTestId('survey-phase-measure')
    expect(measure).toHaveAttribute('aria-current', 'step')
    expect(measure).toHaveAttribute('data-state', 'current')
    expect(measure).toHaveTextContent('Measure · 2 of 2')
    expect(within(measure).queryByRole('button')).toBeNull()

    const setup = screen.getByTestId('survey-phase-setup')
    expect(setup).toHaveAttribute('data-state', 'done')
    expect(setup).toHaveTextContent('Setup')
    expect(setup).toHaveTextContent(', complete')
    fireEvent.click(within(setup).getByRole('button', { name: 'Setup, complete' }))
    expect(onSelect).toHaveBeenCalledWith(STEP_INDEX.setup)
  })

  it('disables a finished phase while the engine is busy', () => {
    render(<SurveyPhases stepIndex={STEP_INDEX.target} onSelect={vi.fn()} busy />)
    expect(
      within(screen.getByTestId('survey-phase-measure')).getByRole('button', { name: /Measure/ }),
    ).toBeDisabled()
  })

  it('draws phases to come as text without a button', () => {
    render(<SurveyPhases stepIndex={STEP_INDEX.setup} onSelect={vi.fn()} />)
    for (const id of ['measure', 'review', 'apply']) {
      const phase = screen.getByTestId(`survey-phase-${id}`)
      expect(phase).toHaveAttribute('data-state', 'todo')
      expect(within(phase).queryByRole('button')).toBeNull()
    }
    expect(within(screen.getByTestId('survey-phase-setup')).queryByRole('button')).toBeNull()
  })
})
