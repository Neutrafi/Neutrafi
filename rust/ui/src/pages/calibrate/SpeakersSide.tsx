import { Lock } from 'lucide-react'
import { RoomPicture } from '@/components/calibrate/RoomPicture'
import { Button } from '@/components/ui/button'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import type { HubRoomModel } from '@/pages/calibrate/calibrateMock'
import type { CalibrateRoute } from '@/pages/calibrate/CalibrateOverview'
import { MeasuredSummary, RoomCurves } from '@/pages/calibrate/MeasuredRoom'
import { MeasureWith } from '@/pages/calibrate/MeasureWith'

const LINK = 'min-h-7 font-semibold text-[var(--nf-accent-ink)] hover:underline'

/** Why room measurement is off here, and the imports that do work on this system. */
function RoomUnavailableNote({ onNavigate }: { onNavigate: (route: CalibrateRoute) => void }) {
  return (
    <>
      {ROOM_MEASUREMENT_UNAVAILABLE} On this system you can{' '}
      <button type="button" className={LINK} onClick={() => onNavigate('headphones')}>
        import a headphone profile
      </button>
      ,{' '}
      <button type="button" className={LINK} onClick={() => onNavigate('import-ir')}>
        import an impulse response
      </button>
      , or use EQ.
    </>
  )
}

export function SpeakersSide({
  room,
  canMeasure,
  revision,
  onNavigate,
}: {
  room: HubRoomModel
  canMeasure: boolean
  revision: number
  onNavigate: (route: CalibrateRoute, profileId?: string) => void
}) {
  const { profile } = room
  return (
    <div className="nf-card grid flex-1 gap-4 !p-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.23fr)]">
      <section
        data-testid="hub-room"
        aria-labelledby="hub-room-title"
        className={`flex min-w-0 flex-col px-4 ${profile || !canMeasure ? 'py-1' : 'py-5'}`}
      >
        {profile ? (
          <MeasuredSummary
            profile={profile}
            room={room}
            canMeasure={canMeasure}
            revision={revision}
            onNavigate={onNavigate}
            unavailable={<RoomUnavailableNote onNavigate={onNavigate} />}
          />
        ) : (
          <>
            <h2
              id="hub-room-title"
              className="max-w-[340px] text-balance text-[32px] font-semibold leading-10 tracking-[-0.03em]"
            >
              Hear your speakers, not your room
            </h2>
            <p className="mt-3 max-w-[420px] text-[14px] leading-[22px] text-[var(--nf-color-text-secondary)]">
              {canMeasure ? (
                'You sit down, Neutrafi plays test sounds, and you hold a microphone at a few spots. About 10 minutes.'
              ) : (
                <RoomUnavailableNote onNavigate={onNavigate} />
              )}
            </p>
            <div className="mt-6 flex flex-wrap gap-3">
              {canMeasure && (
                <Button size="lg" onClick={() => onNavigate('survey')}>
                  Calibrate speakers
                </Button>
              )}
              <Button size="lg" variant="secondary" onClick={() => onNavigate('survey-demo')}>
                Try a demo room
              </Button>
            </div>
          </>
        )}

        {canMeasure && <MeasureWith onNavigate={onNavigate} compact={profile !== null} />}

        <div className="mt-auto pt-3 text-[12px] leading-[18px] text-[var(--nf-color-text-tertiary)]">
          <p className="text-[var(--nf-color-text-secondary)]">
            Have an impulse response?{' '}
            <button type="button" className={LINK} onClick={() => onNavigate('import-ir')}>
              Import a .wav
            </button>
          </p>
          <p>Your current Correction stays on until you apply a new one.</p>
          <p className="flex items-center gap-1.5">
            <Lock className="h-3 w-3 shrink-0" aria-hidden="true" />
            Calibration files are in Neutrafi’s data folder. Recordings are never uploaded.
          </p>
        </div>
      </section>

      {profile ? (
        <RoomCurves curves={profile.curves ?? null} />
      ) : (
        <div className="nf-tile hidden min-h-0 items-center justify-center p-6 lg:flex">
          {/* Sized by the panel, not by the picture, so the card does not grow with it. */}
          <div className="relative h-full min-h-[300px] w-full">
            <RoomPicture spots={4} className="absolute inset-0 h-full" />
          </div>
        </div>
      )}
    </div>
  )
}
