import { EqWorkspace, type EqWorkspaceProps } from '@/components/eq/EqWorkspace'
import { PAGE_TITLE, SoundHeader } from '@/components/eq/SoundHeader'
import { NotHeardNotice } from '@/components/NotHeardNotice'
import { PresetTarget, type PresetTargetProps } from '@/components/target/PresetTarget'
import { RoomTargetSection } from '@/components/target/RoomTargetSection'
import { Button } from '@/components/ui/button'
import { useOutputView } from '@/hooks/useOutputView'
import type { Profile } from '@/types'

type SoundPageProps = Omit<EqWorkspaceProps, 'viewSwitch' | 'soundNotice' | 'onTarget'> &
  PresetTargetProps & {
    view: 'eq' | 'target'
    onViewChange: (view: 'eq' | 'target') => void
    /** The profile that holds the correction; a room profile gets the room target library. */
    activeProfile?: Profile | null
    onRoomProfile?: (profile: Profile) => void
    /** Why the saved EQ could not be read; the EQ editor is not shown then. */
    eqLoadError?: string | null
    onRetryEqLoad?: () => void
  }

export function SoundPage({
  snapshot,
  view,
  onViewChange,
  targetPreset,
  targetValues,
  targetPoints,
  targetError,
  onTargetPreset,
  onTargetValues,
  activeProfile,
  onRoomProfile,
  eqLoadError,
  onRetryEqLoad,
  ...workspace
}: SoundPageProps) {
  const { shown, live } = useOutputView()
  const roomProfile = activeProfile?.correction.mode === 'room' ? activeProfile : null

  const viewSwitch = (
    <div className="nf-segmented nf-segmented-md" role="group" aria-label="EQ view">
      {(['eq', 'target'] as const).map((id) => (
        <button
          key={id}
          type="button"
          className="nf-segment !px-5"
          aria-pressed={view === id}
          onClick={() => onViewChange(id)}
        >
          {id === 'eq' ? 'EQ' : 'Target'}
        </button>
      ))}
    </div>
  )
  // On an output that does not play, the notice above the page says so.
  const soundNotice = live && (
    <NotHeardNotice
      effect={
        view === 'eq'
          ? 'your EQ is not heard. You can still edit it'
          : 'this target is not heard. You can still change it'
      }
    />
  )

  return (
    <div className="nf-page flex flex-1 flex-col gap-2.5" data-fill-page>
      {view === 'eq' && eqLoadError ? (
        <>
          <SoundHeader title={<h1 className={PAGE_TITLE}>EQ</h1>} viewSwitch={viewSwitch} />
          {soundNotice}
          <section
            role="alert"
            className="nf-card flex flex-col gap-3 p-5"
            data-testid="eq-load-error"
          >
            <p className="text-[14px] font-semibold">Your EQ could not be loaded.</p>
            <p className="text-[12px] text-[var(--nf-color-text-secondary)]">{eqLoadError}</p>
            <div>
              <Button onClick={() => onRetryEqLoad?.()}>Retry</Button>
            </div>
          </section>
        </>
      ) : view === 'eq' ? (
        <EqWorkspace
          key={snapshot.output}
          snapshot={snapshot}
          viewSwitch={viewSwitch}
          soundNotice={soundNotice}
          onTarget={
            roomProfile
              ? undefined
              : (id) => {
                  onTargetPreset(id)
                  onViewChange('target')
                }
          }
          {...workspace}
        />
      ) : roomProfile && onRoomProfile ? (
        <RoomTargetSection
          key={roomProfile.id}
          profile={roomProfile}
          onProfile={onRoomProfile}
          viewSwitch={viewSwitch}
          soundNotice={soundNotice}
        />
      ) : (
        <PresetTarget
          key={shown?.id}
          targetPreset={targetPreset}
          targetValues={targetValues}
          targetPoints={targetPoints}
          targetError={targetError}
          onTargetPreset={onTargetPreset}
          onTargetValues={onTargetValues}
          outputName={shown?.id ? shown.name : undefined}
          viewSwitch={viewSwitch}
          soundNotice={soundNotice}
        />
      )}
    </div>
  )
}
