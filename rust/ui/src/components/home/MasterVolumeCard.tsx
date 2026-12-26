import { MainSwitchControls } from '@/components/MainSwitchControls'
import { HeadroomMeter } from '@/components/Meters'
import { headroomDetail } from '@/components/headroomDetail'
import { Button } from '@/components/ui/button'
import { VolumeKnob } from '@/components/VolumeKnob'
import { useMasterVolume } from '@/hooks/useMasterVolume'
import { cn } from '@/lib/utils'
import { volumePathLabel } from '@/lib/volumeApi'
import type { CorrectionSnapshot } from '@/types'

const VOLUME_PATHS = ['USB', 'Hardware', 'Software'] as const

/** Volume, the main switch and the headroom of the output that plays. */
export function MasterVolumeCard({
  master,
  playing,
}: {
  master: ReturnType<typeof useMasterVolume>
  playing: CorrectionSnapshot | null
}) {
  const activePath = volumePathLabel(master.path)
  return (
    <section
      className="nf-card flex min-w-0 flex-col p-5"
      aria-labelledby="home-master-title"
      data-testid="master-volume-card"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h2
            id="home-master-title"
            className="whitespace-nowrap text-[13px] font-semibold leading-5"
          >
            Master volume
          </h2>
          <p className="truncate text-[12.5px] leading-4 text-[var(--nf-color-text-secondary)]">
            {master.output?.name ??
              (master.outputError !== null
                ? "Couldn't load outputs"
                : master.loaded
                  ? 'No active output'
                  : ' ')}
          </p>
        </div>
        {/* Which volume the knob drives; an indicator, the backend picks the path. */}
        <div
          className="nf-segmented shrink-0 !gap-0"
          data-testid="master-volume-mode"
          data-path={activePath}
        >
          <span className="sr-only">Volume path: {activePath}</span>
          {VOLUME_PATHS.map((label) => (
            <span
              key={label}
              aria-hidden="true"
              className={cn(
                // Tighter below 1128 px, where the card is under its 372 px design width.
                'rounded-full px-[9px] py-1 text-[11px] leading-[14px] max-[1127px]:px-1.5',
                label === activePath
                  ? 'bg-[linear-gradient(180deg,var(--nf-glass-selected-top),var(--nf-glass-selected-bottom))] font-semibold text-foreground shadow-[inset_0_1px_0_var(--nf-glass-spec),var(--nf-shadow-1)]'
                  : 'font-medium text-[var(--nf-color-text-secondary)]',
              )}
            >
              {label}
            </span>
          ))}
        </div>
      </div>

      <div className="flex flex-1 flex-col items-center justify-center py-4">
        <VolumeKnob
          key={master.deviceId}
          value={master.value ?? 0}
          onChange={master.setValue}
          disabled={!master.writable}
          size="lg"
          label=""
          ariaLabel="Master volume"
          hint=""
          dialClassName="w-[clamp(168px,calc(100vh-570px),236px)]"
        />
        {master.muted && (
          <div className="mt-1 flex items-center gap-2">
            <span className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Muted
            </span>
            <Button size="sm" variant="secondary" onClick={master.toggleMute}>
              Unmute
            </Button>
          </div>
        )}
        {master.reason && (
          <p className="mt-1 max-w-[260px] text-center text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            {master.reason}
          </p>
        )}
        {master.writeError && (
          <p
            role="alert"
            className="mt-1 max-w-[260px] text-center text-[11px] leading-[14px] text-[var(--nf-color-feedback-warning)]"
          >
            {master.writeError}
          </p>
        )}
      </div>

      <div className="border-t border-[var(--nf-color-border-subtle)] pt-5">
        <MainSwitchControls />
      </div>

      <HeadroomMeter
        className="mt-6"
        headroomDb={playing?.headroomDb ?? null}
        detail={headroomDetail(playing)}
      />
    </section>
  )
}
