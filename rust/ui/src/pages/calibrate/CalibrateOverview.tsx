import { Headphones, Speaker } from 'lucide-react'
import { useOutputView } from '@/hooks/useOutputView'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { hubRoomModel, type HubRoomModel } from '@/pages/calibrate/calibrateMock'
import { DraftStrip } from '@/pages/calibrate/DraftStrip'
import { HeadphonesSide } from '@/pages/calibrate/HeadphonesSide'
import { SpeakersSide } from '@/pages/calibrate/SpeakersSide'
import { useCalibrateSide, type CalibrateSide } from '@/pages/calibrate/useCalibrateSide'
import { useHeadphoneProfiles } from '@/pages/calibrate/useHeadphoneProfiles'
import { useOnlineHeadphones } from '@/pages/calibrate/useOnlineHeadphones'
import type { OnlineAttribution } from '@/lib/eqOnlineApi'
import type { HeadphoneCorrection, Profile } from '@/types'

export type CalibrateRoute =
  | 'hub'
  | 'survey'
  | 'survey-resume'
  | 'survey-demo'
  | 'survey-refine'
  | 'microphones'
  | 'import-ir'
  | 'verify'
  | 'headphones'

export interface HeadphoneActions {
  /** Saves a correction as a profile. Changes nothing you hear. */
  onSaveProfile: (correction: HeadphoneCorrection, online?: OnlineAttribution) => Promise<Profile>
  /** Gives the output on screen the correction of a profile. */
  onActivate: (profileId: string) => Promise<unknown>
  activeProfileId: string | null
}

interface CalibrateOverviewProps extends HeadphoneActions {
  /** The address is /calibrate/headphones, which always shows that side. */
  headphonesAddress: boolean
  /** Refine and Verify name the room they are for. */
  onNavigate: (route: CalibrateRoute, profileId?: string) => void
  onDiscardDraft: () => Promise<void>
  /** A new measurement was asked for while a draft is kept: it starts once that one is discarded. */
  askDiscard?: boolean
  revision?: number
}

function subtitle(side: CalibrateSide, room: HubRoomModel, canMeasure: boolean): string {
  if (side === 'headphones') return 'Find your model and use a correction made for it.'
  const { profile, stale } = room
  if (!profile) {
    return canMeasure
      ? 'Measure at your seat, then listen to the difference.'
      : 'Try the demo room, or import a headphone profile.'
  }
  if (profile.name === 'Demo room (simulated)') {
    return 'This is the demo room. Measure your own room next.'
  }
  if (profile.rmsDb === null) return 'Your room is measured, but not checked at your seat yet.'
  return stale
    ? 'The last check didn’t pass. Re-verify, or measure again.'
    : 'Your room is measured and verified. Measure again after you move speakers or furniture.'
}

const SIDES: ReadonlyArray<{ id: CalibrateSide; label: string; Icon: typeof Speaker }> = [
  { id: 'speakers', label: 'Speakers', Icon: Speaker },
  { id: 'headphones', label: 'Headphones', Icon: Headphones },
]

/** The Calibrate page: one card with a Speakers side and a Headphones side. */
export function CalibrateOverview({
  headphonesAddress,
  onNavigate,
  onDiscardDraft,
  askDiscard = false,
  revision = 0,
  onSaveProfile,
  onActivate,
  activeProfileId,
}: CalibrateOverviewProps) {
  const canMeasure = useHostPermissions()?.roomMeasurement !== false
  const { shown } = useOutputView()
  const room = hubRoomModel(shown && { id: shown.id, correction: shown.sound.correction })
  const saved = useHeadphoneProfiles()
  const online = useOnlineHeadphones(shown?.name)
  const [picked, pick] = useCalibrateSide({
    activeProfileId,
    saved,
    matched: online.connected !== null,
  })
  // The question about the draft belongs to the measurement.
  const side = askDiscard ? 'speakers' : headphonesAddress ? 'headphones' : picked

  return (
    <div className="nf-page flex min-h-full flex-col gap-4" data-revision={revision}>
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
        <div className="min-w-0">
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Calibrate</h1>
          <p className="mt-1 text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            {subtitle(side, room, canMeasure)}
          </p>
        </div>
        <div className="nf-segmented" role="group" aria-label="What to calibrate">
          {SIDES.map(({ id, label, Icon }) => (
            <button
              key={id}
              type="button"
              className="nf-segment flex items-center gap-2 !px-5 !py-2 !text-[13px]"
              aria-pressed={side === id}
              onClick={() => {
                pick(id)
                onNavigate(id === 'headphones' ? 'headphones' : 'hub')
              }}
            >
              <Icon className="h-4 w-4" aria-hidden="true" />
              {label}
            </button>
          ))}
        </div>
      </div>

      {side === 'speakers' ? (
        <>
          <DraftStrip
            askDiscard={askDiscard}
            canMeasure={canMeasure}
            onNavigate={onNavigate}
            onDiscardDraft={onDiscardDraft}
          />
          <SpeakersSide
            room={room}
            canMeasure={canMeasure}
            revision={revision}
            onNavigate={onNavigate}
          />
        </>
      ) : (
        <HeadphonesSide
          saved={saved}
          online={online}
          onSaveProfile={onSaveProfile}
          onActivate={onActivate}
          activeProfileId={activeProfileId}
        />
      )}
    </div>
  )
}
