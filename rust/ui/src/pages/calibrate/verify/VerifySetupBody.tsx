import type { RefObject } from 'react'
import type { SurveyEngine, SurveyState } from '@/lib/survey'
import { micKey } from '@/lib/survey/surveyMic'
import { SetupStep } from '../steps/SetupStep'
import { LevelStep } from '../steps/LevelStep'

/** Verify Setup reuses the survey's setup fields and its level check. */
export function VerifySetupBody({
  state,
  engine,
  measurementAvailable,
  onPhoneTakesChange,
  headingRef,
}: {
  state: SurveyState
  engine: SurveyEngine
  measurementAvailable: boolean
  onPhoneTakesChange?: (unsaved: boolean) => void
  headingRef?: RefObject<HTMLHeadingElement | null>
}) {
  return (
    <div className="space-y-4">
      <SetupStep
        state={state}
        engine={engine}
        measurementAvailable={measurementAvailable}
        onPhoneTakesChange={onPhoneTakesChange}
        headingRef={headingRef}
        verify
      />
      {measurementAvailable && (
        <LevelStep key={micKey(state.draft.setup)} state={state} engine={engine} />
      )}
    </div>
  )
}
