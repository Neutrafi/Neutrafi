import { useEffect, useState, type ReactNode } from 'react'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import * as api from '@/lib/api'
import { storageUsage } from '@/lib/capturePersistence'
import { loadRefineRecord, type SavedRoomProfile } from '@/lib/survey'
import type { HubRoomModel } from '@/pages/calibrate/calibrateMock'
import type { CalibrateRoute } from '@/pages/calibrate/CalibrateOverview'
import { StatePill } from '@/pages/calibrate/StatePill'
import { NO_DESIGN_INPUT_REASON, verifyBlockReason } from '@/pages/calibrate/verify/verifyReadiness'

const MUTED = 'text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]'

function dbValue(value: number | null): string {
  return value === null ? '—' : `${value.toFixed(1)} dB`
}

function Stat({ value, label }: { value: string; label: string }) {
  return (
    <div>
      <p className="text-[17px] font-semibold tabular-nums">{value}</p>
      <p className={MUTED}>{label}</p>
    </div>
  )
}

/** The words and actions of a measured room. */
export function MeasuredSummary({
  profile,
  room,
  canMeasure,
  revision,
  onNavigate,
  unavailable,
}: {
  profile: SavedRoomProfile
  room: HubRoomModel
  canMeasure: boolean
  revision: number
  onNavigate: (route: CalibrateRoute, profileId?: string) => void
  /** Shown in place of Measure again where rooms cannot be measured. */
  unavailable: ReactNode
}) {
  const stale = room.stale || profile.rmsDb === null
  // Refine stays on the profile while its survey is kept.
  const refineRecord = profile.profileId ? loadRefineRecord(profile.profileId) : null
  const refineSurveyId = refineRecord?.draft.id ?? null
  // Recordings are deleted after 30 days without use, or on request; the record stays.
  const [recordingsGoneOf, setRecordingsGoneOf] = useState<string | null>(null)
  useEffect(() => {
    if (!refineSurveyId) return
    let cancelled = false
    void storageUsage(refineSurveyId)
      .then((bytes) => {
        if (!cancelled) setRecordingsGoneOf(bytes === 0 ? refineSurveyId : null)
      })
      .catch(() => {
        // Refine itself names each recording it cannot read.
      })
    return () => {
      cancelled = true
    }
  }, [refineSurveyId, revision])
  const recordingsGone = refineSurveyId !== null && recordingsGoneOf === refineSurveyId
  const baseVerifyBlocked = verifyBlockReason(profile, refineRecord, canMeasure)
  const verifyProfileId = profile.profileId ?? null
  const [missingDesignFor, setMissingDesignFor] = useState<string | null>(null)
  useEffect(() => {
    let cancelled = false
    if (!verifyProfileId || baseVerifyBlocked) return
    void api
      .roomHasDesignInput(verifyProfileId)
      .then((available) => {
        if (!cancelled) setMissingDesignFor(available ? null : verifyProfileId)
      })
      .catch(() => {
        // A profile that cannot be read is reported when the check opens.
      })
    return () => {
      cancelled = true
    }
  }, [baseVerifyBlocked, revision, verifyProfileId])
  const verifyBlocked =
    baseVerifyBlocked ??
    (verifyProfileId !== null && missingDesignFor === verifyProfileId
      ? { code: 'no-design' as const, reason: NO_DESIGN_INPUT_REASON }
      : null)

  return (
    <>
      <div className="flex items-center gap-3">
        <h2
          id="hub-room-title"
          className="min-w-0 truncate text-[24px] font-semibold leading-8 tracking-[-0.02em]"
          title={profile.name}
        >
          {profile.name}
        </h2>
        <span className="shrink-0">
          <StatePill
            tone={stale ? 'stale' : 'done'}
            label={profile.rmsDb === null ? 'Not verified' : stale ? 'Check failed' : 'Verified'}
          />
        </span>
      </div>
      <p className={`${MUTED} tabular-nums`}>
        Measured {room.ageLabel} · {profile.activePoints}{' '}
        {profile.activePoints === 1 ? 'spot' : 'spots'}
      </p>
      <div className="mt-3 flex flex-wrap gap-x-10 gap-y-2">
        <Stat value={dbValue(profile.rmsDb)} label="RMS error" />
        <Stat value={profile.rt60S === null ? '—' : `${profile.rt60S.toFixed(2)} s`} label="RT60" />
        <Stat
          value={
            profile.safetyGainDb === null
              ? '—'
              : `${profile.safetyGainDb.toFixed(1).replace('-', '−')} dB`
          }
          label="Safety gain"
        />
      </div>
      <p className="mt-3 text-[12.5px] text-[var(--nf-color-text-secondary)] tabular-nums">
        {stale
          ? profile.rmsDb === null
            ? 'No seat check is recorded yet.'
            : `Last check didn’t pass · ${dbValue(profile.rmsDb)} RMS`
          : `${dbValue(profile.rmsDb)} from target at your seat`}
      </p>
      <div className="mt-3 flex flex-wrap items-center gap-2">
        {canMeasure && (
          <Button size="lg" onClick={() => onNavigate('survey')}>
            Measure again
          </Button>
        )}
        {refineRecord && (
          <Button
            variant="secondary"
            data-testid="hub-refine"
            disabled={recordingsGone}
            aria-describedby={recordingsGone ? 'hub-refine-reason' : undefined}
            onClick={() => onNavigate('survey-refine', profile.profileId)}
          >
            Refine
          </Button>
        )}
        <Button
          variant="secondary"
          disabled={verifyBlocked !== null}
          aria-describedby={verifyBlocked ? 'hub-reverify-reason' : undefined}
          onClick={() => onNavigate('verify', profile.profileId)}
        >
          Re-verify
        </Button>
      </div>
      {!canMeasure && (
        <p className="mt-2 text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
          {unavailable}
        </p>
      )}
      {recordingsGone && (
        <p id="hub-refine-reason" className={`mt-2 ${MUTED}`}>
          The recordings of this measurement were deleted, so it cannot be refined. Measure the room
          again.
        </p>
      )}
      {verifyBlocked && (
        <p id="hub-reverify-reason" data-testid="hub-reverify-reason" className={`mt-2 ${MUTED}`}>
          {verifyBlocked.reason}{' '}
          <button
            type="button"
            className="font-semibold text-[var(--nf-accent-ink)] hover:underline"
            onClick={() => onNavigate('survey')}
          >
            New measurement
          </button>
        </p>
      )}
    </>
  )
}

/** The response before and after correction, against the target. */
export function RoomCurves({ curves }: { curves: SavedRoomProfile['curves'] | null }) {
  if (!curves) {
    return (
      <div className="nf-tile flex min-h-[220px] items-center justify-center p-5 text-center text-[12px] text-[var(--nf-color-text-secondary)]">
        Before and after curves appear here after your next measurement.
      </div>
    )
  }
  return (
    <div className="nf-tile flex min-w-0 flex-col p-4" data-testid="hub-room-chart">
      <div className="relative min-h-[220px] flex-1">
        <div className="absolute inset-0">
          <ResponseCurve
            measured={curves.before}
            target={curves.target}
            response={curves.after}
            height="100%"
            showLegend={false}
            showNodes={false}
            ariaLabel="Room response before and after correction, against the target"
          />
        </div>
      </div>
      <ul className="mt-2 flex gap-[18px] px-2 text-[12px] text-[var(--nf-color-text-secondary)]">
        <li className="flex items-center gap-2">
          <span
            className="h-[2px] w-[18px] bg-[var(--nf-color-chart-series-measured)]"
            aria-hidden="true"
          />
          Before
        </li>
        <li className="flex items-center gap-2">
          <span
            className="w-[18px] border-t-[1.5px] border-dashed border-[var(--nf-color-chart-series-target)]"
            aria-hidden="true"
          />
          Target
        </li>
        <li className="flex items-center gap-2">
          <span
            className="h-[3px] w-[18px] rounded-full bg-[var(--nf-color-chart-series-corrected)] shadow-[0_0_6px_var(--nf-glow)]"
            aria-hidden="true"
          />
          After
        </li>
      </ul>
    </div>
  )
}
