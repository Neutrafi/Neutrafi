import { AudioWaveform, CircleAlert } from 'lucide-react'
import { useMemo } from 'react'
import { MenuButton } from '@/components/eq/MenuButton'
import { HomeHalf, MenuName, NAME_BUTTON } from '@/components/home/HomeHalf'
import { MiniCurve } from '@/components/home/MiniCurve'
import { Button } from '@/components/ui/button'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useOutputView } from '@/hooks/useOutputView'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import { pickableProfiles } from '@/lib/profiles'
import { measuredAtFromProfile, profileAgeLabel } from '@/lib/reminder'
import { formatAge, loadRoomProfile, type SavedRoomProfile } from '@/lib/survey'
import { calibrateActionPath, HEADPHONES_PATH, navigateTo } from '@/onboarding/navigation'
import type { Profile, ProfileSummary, ResponsePoint } from '@/types'

interface Row {
  label: string
  value: string
  warn?: boolean
}

const spots = (count: number) => `${count} ${count === 1 ? 'spot' : 'spots'}`

/** What is known about the room behind a correction, the check at the seat first. */
function roomRows(room: SavedRoomProfile | null, profile: Profile | null): Row[] {
  if (!room) {
    const measuredAt = profile && measuredAtFromProfile(profile)
    return [
      {
        label: measuredAt ? profileAgeLabel(new Date(), measuredAt) : 'Not measured here',
        value: '',
      },
    ]
  }
  const age = formatAge(room.verifiedAt)
  const count = spots(room.activePoints)
  if (room.rmsDb === null) {
    return [
      { label: `Measured ${age}`, value: count },
      { label: 'Not checked at your seat yet', value: '' },
    ]
  }
  const error = `${room.rmsDb.toFixed(1)} dB`
  return room.stale
    ? [
        { label: 'Last check didn’t pass', value: error, warn: true },
        { label: `Checked ${age}`, value: count },
      ]
    : [
        { label: 'From target at your seat', value: error },
        { label: `Verified ${age}`, value: count },
      ]
}

/** The correction of the output on screen: its curve, how well it fits, and its check. */
export function CorrectionHalf({
  summary,
  profiles,
  profile,
  curve,
  targetName,
  onSelect,
  onOpenTarget,
}: {
  summary: ProfileSummary
  profiles: ReadonlyArray<ProfileSummary>
  profile: Profile | null
  /** What the correction and the target change. */
  curve: ResponsePoint[]
  /** The target in the sound, or null for none. */
  targetName: string | null
  onSelect: (profile: ProfileSummary) => void
  onOpenTarget: () => void
}) {
  const canMeasure = useHostPermissions()?.roomMeasurement !== false
  const { shown } = useOutputView()
  const outputId = shown?.id
  const correction = shown?.sound.correction
  const room = useMemo(() => {
    const saved = loadRoomProfile(correction === undefined ? null : { id: outputId, correction })
    // The room of the output can belong to another correction than the one on screen.
    return saved?.profileId && correction && saved.profileId !== correction ? null : saved
  }, [correction, outputId])

  const none = summary.kind === 'flat'
  const choices = pickableProfiles(profiles, summary.id)
  const hasOther = choices.some(({ id }) => id !== summary.id)
  const name = !none ? summary.name : hasOther ? 'No correction' : 'None yet'
  const rows: Row[] =
    summary.kind === 'room'
      ? roomRows(room, profile)
      : profile?.correction.mode === 'headphone'
        ? [{ label: 'Headphone file', value: profile.correction.source }]
        : []

  return (
    <HomeHalf
      label="Correction"
      icon={AudioWaveform}
      empty={none}
      testId="home-correction"
      actions={
        summary.kind === 'room' && (
          <Button
            disabled={!canMeasure}
            onClick={() => navigateTo('calibrate', undefined, calibrateActionPath(room))}
          >
            {room ? 'Verify' : 'Measure'}
          </Button>
        )
      }
    >
      {hasOther ? (
        <div className="-ml-1.5 flex min-w-0">
          <MenuButton
            label={`Correction: ${name}`}
            variant="ghost"
            align="left"
            className={NAME_BUTTON}
            items={choices.map((choice) => ({
              id: choice.id,
              label: choice.kind === 'flat' ? 'No correction' : choice.name,
              checked: choice.id === summary.id,
              onSelect: () => onSelect(choice),
            }))}
          >
            <MenuName>{name}</MenuName>
          </MenuButton>
        </div>
      ) : (
        <p className="flex h-7 items-center text-[15px] font-semibold tracking-[-0.01em]">{name}</p>
      )}

      <MiniCurve lines={[{ points: curve }]} className="my-3 min-h-[56px] w-full flex-1" />

      {none && (
        <p className="text-[12.5px] leading-[18px] text-[var(--nf-color-text-secondary)]">
          {canMeasure
            ? 'Even out what your room or headphones add. Measure with a phone or a microphone, or import a headphone file.'
            : ROOM_MEASUREMENT_UNAVAILABLE}
        </p>
      )}
      <dl className="flex flex-col gap-2 text-[12.5px] leading-[18px]">
        {rows.map((row) => (
          <div key={row.label} className="flex items-center justify-between gap-3">
            <dt className="flex min-w-0 items-center gap-1.5 text-[var(--nf-color-text-secondary)]">
              {row.warn && (
                <CircleAlert
                  className="h-3.5 w-3.5 shrink-0 text-[var(--nf-color-feedback-warning)]"
                  aria-hidden="true"
                />
              )}
              <span className="truncate">{row.label}</span>
            </dt>
            <dd className="shrink-0 font-semibold tabular-nums">{row.value}</dd>
          </div>
        ))}
        {targetName && (
          <div className="flex items-center justify-between gap-3">
            <dt className="text-[var(--nf-color-text-secondary)]">Target</dt>
            <dd className="min-w-0">
              <button
                type="button"
                title="Fine tune the target in EQ"
                onClick={onOpenTarget}
                className="block max-w-full truncate font-semibold hover:underline"
              >
                {targetName}
              </button>
            </dd>
          </div>
        )}
      </dl>
      {summary.kind === 'room' && !canMeasure && (
        <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          {ROOM_MEASUREMENT_UNAVAILABLE}
        </p>
      )}
      {none && (
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            variant="secondary"
            disabled={!canMeasure}
            onClick={() => navigateTo('calibrate', undefined, calibrateActionPath(null))}
          >
            Measure
          </Button>
          <Button
            variant="secondary"
            onClick={() => navigateTo('calibrate', undefined, HEADPHONES_PATH)}
          >
            Import…
          </Button>
        </div>
      )}
    </HomeHalf>
  )
}
