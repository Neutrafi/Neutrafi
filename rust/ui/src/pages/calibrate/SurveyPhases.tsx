import { Check } from 'lucide-react'
import { phaseIndexFor, surveyPhases } from '@/lib/survey'
import { cn } from '@/lib/utils'

interface SurveyPhasesProps {
  stepIndex: number
  /** A finished phase goes back to its first step. */
  onSelect: (stepIndex: number) => void
  busy?: boolean
}

/**
 * The survey's one progress bar: Setup, Measure, Review and Listen & apply.
 * Finished phases go back to their first step, and the current phase shows
 * the place among its own steps.
 */
export function SurveyPhases({ stepIndex, onSelect, busy = false }: SurveyPhasesProps) {
  const phases = surveyPhases()
  const current = phaseIndexFor(stepIndex)
  const content = (phase: (typeof phases)[number], index: number) => (
    <>
      <span
        aria-hidden="true"
        className="nf-step-badge"
        data-state={index === current ? 'current' : index < current ? 'done' : 'todo'}
      >
        {index < current ? <Check className="h-3 w-3" strokeWidth={3} /> : index + 1}
      </span>
      <span>{phase.label}</span>
      {index === current && phase.steps.length > 1 && (
        <span className="font-normal text-[var(--nf-color-text-secondary)]">
          {` · ${phase.steps.indexOf(stepIndex) + 1} of ${phase.steps.length}`}
        </span>
      )}
      <span className="sr-only">
        {index === current ? ', current phase' : index < current ? ', complete' : ''}
      </span>
    </>
  )
  return (
    <nav aria-label="Measurement phases" data-testid="survey-phases" className="min-w-0">
      <ol className="flex flex-wrap items-center justify-center gap-x-2.5 gap-y-1">
        {phases.map((phase, index) => {
          const active = index === current
          const done = index < current
          return (
            <li
              key={phase.id}
              aria-current={active ? 'step' : undefined}
              data-testid={`survey-phase-${phase.id}`}
              data-state={active ? 'current' : done ? 'done' : 'todo'}
              className="flex items-center gap-2.5"
            >
              {index > 0 && (
                <span
                  aria-hidden="true"
                  className={cn(
                    'h-px w-4 sm:w-8',
                    index <= current ? 'bg-[var(--accent)]' : 'bg-[var(--nf-color-border-default)]',
                  )}
                />
              )}
              {done ? (
                <button
                  type="button"
                  aria-label={`${phase.label}, complete`}
                  onClick={() => onSelect(phase.steps[0])}
                  disabled={busy}
                  className="inline-flex items-center gap-2 rounded-full py-1 pl-1 pr-3 text-[13px] font-medium text-[var(--nf-color-text-secondary)] transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-[var(--nf-color-text-primary)] disabled:cursor-not-allowed disabled:opacity-55"
                >
                  {content(phase, index)}
                </button>
              ) : (
                <span
                  className={cn(
                    'inline-flex items-center gap-2 rounded-full py-1 pl-1 pr-3 text-[13px] font-medium',
                    active
                      ? 'nf-control font-semibold text-[var(--nf-color-text-primary)]'
                      : 'text-[var(--nf-color-text-tertiary)]',
                  )}
                >
                  {content(phase, index)}
                </span>
              )}
            </li>
          )
        })}
      </ol>
    </nav>
  )
}
