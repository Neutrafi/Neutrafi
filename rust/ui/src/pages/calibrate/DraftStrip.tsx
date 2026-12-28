import { useState } from 'react'
import { Pause } from 'lucide-react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { hasUnresumableDraft, loadSavedDraft } from '@/lib/survey'
import { mockDraft } from '@/pages/calibrate/calibrateMock'
import type { CalibrateRoute } from '@/pages/calibrate/CalibrateOverview'
import { StatePill } from '@/pages/calibrate/StatePill'

/** A kept draft, above the card, and the question before it is thrown away. */
export function DraftStrip({
  askDiscard,
  canMeasure,
  onNavigate,
  onDiscardDraft,
}: {
  askDiscard: boolean
  canMeasure: boolean
  onNavigate: (route: CalibrateRoute) => void
  onDiscardDraft: () => Promise<void>
}) {
  const [discardOpen, setDiscardOpen] = useState(false)
  const [discardError, setDiscardError] = useState<string | null>(null)
  const [discardBusy, setDiscardBusy] = useState(false)
  const [dismissed, setDismissed] = useState(false)
  const keepDraft = () => {
    setDiscardOpen(false)
    setDiscardError(null)
    if (askDiscard) onNavigate('hub')
  }
  const draft = mockDraft()
  const showDraft = !dismissed && (draft.captured > 0 || loadSavedDraft() !== null)
  const showRestart = !dismissed && !showDraft && hasUnresumableDraft()

  return (
    <>
      {showDraft && (
        <section
          aria-labelledby="hub-draft-title"
          data-testid="hub-draft"
          className="nf-tile flex flex-wrap items-center gap-3 px-5 py-3"
        >
          <span
            className="nf-well flex h-8 w-8 shrink-0 items-center justify-center !rounded-full text-[var(--nf-color-text-secondary)]"
            aria-hidden="true"
          >
            <Pause className="h-3.5 w-3.5" />
          </span>
          <div className="min-w-0 flex-1">
            <p className="flex items-center gap-2 text-[13px] font-semibold" id="hub-draft-title">
              Draft measurement
              <StatePill tone="draft" label="In progress" />
            </p>
            <p
              className="truncate text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]"
              title={draft.draft.name}
            >
              {draft.captured} of {draft.planned} spots · saved {draft.ageLabel} ·{' '}
              {draft.draft.name}
            </p>
          </div>
          {canMeasure && (
            <Button size="sm" onClick={() => onNavigate('survey-resume')}>
              Resume
            </Button>
          )}
          <Button variant="ghost" size="sm" onClick={() => setDiscardOpen(true)}>
            Discard
          </Button>
        </section>
      )}

      {showRestart && (
        <section
          aria-labelledby="hub-restart-title"
          data-testid="hub-draft-restart"
          className="nf-tile flex flex-wrap items-center gap-3 px-5 py-3"
        >
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-semibold" id="hub-restart-title">
              Draft measurement
            </p>
            <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
              This draft is from an older version of the measurement and can’t be resumed.
            </p>
          </div>
          <Button
            size="sm"
            onClick={() =>
              void onDiscardDraft()
                .catch(() => undefined)
                .then(() => onNavigate('survey'))
            }
          >
            Start over
          </Button>
        </section>
      )}

      {(discardOpen || askDiscard) && (
        <AccessibleDialog
          title="Discard this draft?"
          description={`${
            draft.captured === 0
              ? 'No spot is measured yet.'
              : draft.captured === 1
                ? '1 spot will be lost.'
                : `${draft.captured} spots will be lost.`
          } No profile has been saved from this survey.`}
          onClose={keepDraft}
          widthClass="max-w-[420px]"
          footer={
            <>
              <Button variant="ghost" size="sm" onClick={keepDraft} disabled={discardBusy}>
                Keep draft
              </Button>
              <Button
                variant="destructive"
                size="sm"
                disabled={discardBusy}
                onClick={() => {
                  setDiscardBusy(true)
                  setDiscardError(null)
                  void onDiscardDraft()
                    .then(() => {
                      setDiscardOpen(false)
                      setDismissed(true)
                      if (askDiscard) onNavigate('survey')
                    })
                    .catch((error: unknown) => setDiscardError(String(error)))
                    .finally(() => setDiscardBusy(false))
                }}
              >
                Discard draft
              </Button>
            </>
          }
        >
          {discardError && (
            <p
              role="alert"
              data-tone="danger"
              className="nf-notice px-3.5 py-2.5 text-[12px] leading-[18px]"
            >
              {discardError}
            </p>
          )}
        </AccessibleDialog>
      )}
    </>
  )
}
