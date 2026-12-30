import { useMemo, useState } from 'react'
import { ImportSheet } from '@/components/eq/ImportSheet'
import type { OnlineAttribution } from '@/lib/eqOnlineApi'
import { CorrectionHalf } from '@/components/home/CorrectionHalf'
import { EqHalf } from '@/components/home/EqHalf'
import { HomeStart } from '@/components/home/HomeStart'
import { MasterVolumeCard } from '@/components/home/MasterVolumeCard'
import { ReMeasureNotice } from '@/components/home/ReMeasureNotice'
import { YourSound } from '@/components/home/YourSound'
import { EffectSetupNotice } from '@/components/EffectSetupNotice'
import { VolumeKeysNotice } from '@/components/VolumeKeysNotice'
import { UpdateNotice } from '@/components/update/UpdateNotice'
import type { AppTabId } from '@/components/TabBar'
import { useCorrection } from '@/hooks/useCorrection'
import type { useEq } from '@/hooks/useEq'
import { useEqEntry } from '@/hooks/useEqEntry'
import { useMasterVolume } from '@/hooks/useMasterVolume'
import { useOutputView } from '@/hooks/useOutputView'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { hasOwnProfile } from '@/lib/profiles'
import { roomTargetName } from '@/lib/roomTargets'
import { switchStatus } from '@/lib/switchStatus'
import type { TargetPresetId, TargetValues } from '@/lib/target'
import { volumePathLabel } from '@/lib/volumeApi'
import { eqName, isFlat, soundCurves, soundTitle, targetName } from '@/lib/yourSound'
import { useOnboarding } from '@/onboarding/onboardingStore'
import type { CorrectionSnapshot, HeadphoneCorrection, Profile, ProfileSummary } from '@/types'

interface HomePageProps {
  /** The EQ of the output on screen, which need not be the one that plays. */
  eq: Pick<
    ReturnType<typeof useEq>,
    'snapshot' | 'loadError' | 'refresh' | 'setGraphicBand' | 'loadEntry' | 'setEntry'
  >
  correction: CorrectionSnapshot | null
  /** What plays now, for the volume card. Left out, it is what is on screen. */
  playing?: CorrectionSnapshot | null
  targetValues: TargetValues
  targetPreset: TargetPresetId
  /** The correction on screen, by name. */
  summary: ProfileSummary
  profiles: ReadonlyArray<ProfileSummary>
  onProfileSelect: (profile: ProfileSummary) => void
  /** The profile that holds the correction on screen. */
  profile?: Profile | null
  onSaveHeadphoneProfile: (
    correction: HeadphoneCorrection,
    online?: OnlineAttribution,
  ) => Promise<unknown>
  onOpenTarget: () => void
  onTabChange: (tab: AppTabId) => void
}

export function HomePage({
  eq,
  correction,
  playing = correction,
  targetValues,
  targetPreset,
  summary,
  profiles,
  onProfileSelect,
  profile = null,
  onSaveHeadphoneProfile,
  onOpenTarget,
  onTabChange,
}: HomePageProps) {
  const stage = useCorrection()
  const { live } = useOutputView()
  const { audio } = useSystemAudio()
  const { state: onboarding } = useOnboarding()
  const master = useMasterVolume()
  const [importOpen, setImportOpen] = useState(false)
  const { settings } = eq.snapshot
  const entry = useEqEntry({
    snapshot: eq.snapshot,
    onLoadEntry: eq.loadEntry,
    onEntry: eq.setEntry,
    onSaveHeadphoneProfile,
  })
  const curves = useMemo(
    () => soundCurves(settings, correction?.settings ?? null, targetValues),
    [settings, correction, targetValues],
  )
  const shownEq = eqName(settings, entry.selected)
  // A room correction is designed to a target of its own.
  const shownTarget =
    summary.kind === 'room'
      ? profile && roomTargetName(profile)
      : targetName(targetPreset, targetValues)
  const title = soundTitle(summary, shownTarget, shownEq, curves)

  // Laid over the chart of filters that are not in the sound now.
  const notApplied =
    live && (!stage.enabled || stage.bypassed)
      ? switchStatus({ ...stage, running: true }).label
      : undefined
  const applied = audio.running && live && !notApplied

  const nothingYet =
    onboarding.wizardDone &&
    !onboarding.checklistDismissed &&
    summary.kind === 'flat' &&
    isFlat(curves.correction) &&
    shownEq === 'Flat' &&
    eq.loadError === null &&
    profiles.length > 0 &&
    !hasOwnProfile(profiles) &&
    entry.library.loaded &&
    entry.library.entries.length === 0

  return (
    // Design gutter is 24 px (20 px in compact density, as .nf-page).
    <div className="nf-page h-full !px-6 !py-4 [[data-density=compact]_&]:!px-5">
      <h1 className="sr-only">Home</h1>

      <div className="grid min-h-full gap-4 md:grid-cols-[minmax(0,1fr)_clamp(300px,33vw,372px)] md:gap-x-5">
        <div className="flex min-w-0 flex-col gap-4">
          <EffectSetupNotice />

          <UpdateNotice />

          <VolumeKeysNotice ownVolume={volumePathLabel(master.path) !== 'Software'} />

          <ReMeasureNotice profile={profile} onMeasureAgain={() => onTabChange('calibrate')} />

          {nothingYet ? (
            <HomeStart onImportEq={() => setImportOpen(true)} />
          ) : (
            <YourSound
              name={title.name}
              detail={`${title.layers} · ${applied ? 'applied now' : 'not applied now'}`}
              correctionLabel={summary.kind === 'flat' ? 'Target' : 'Correction'}
              curves={curves}
              notApplied={notApplied}
              error={
                correction?.correctionError &&
                `${summary.name} is left out of the sound: ${correction.correctionError}`
              }
            >
              <CorrectionHalf
                summary={summary}
                profiles={profiles}
                profile={profile}
                curve={curves.correction}
                targetName={shownTarget}
                onSelect={onProfileSelect}
                onOpenTarget={onOpenTarget}
              />
              <EqHalf
                settings={settings}
                entry={entry}
                loadError={eq.loadError}
                onRetry={() => void eq.refresh()}
                onGraphicBand={eq.setGraphicBand}
                onImport={() => setImportOpen(true)}
              />
            </YourSound>
          )}
        </div>

        <MasterVolumeCard master={master} playing={playing} />
      </div>

      {importOpen && (
        <ImportSheet
          initial={null}
          onClose={() => setImportOpen(false)}
          onImport={async (choice) => {
            // A failure keeps the sheet open with the error.
            await entry.importChoice(choice)
            setImportOpen(false)
          }}
        />
      )}
    </div>
  )
}
