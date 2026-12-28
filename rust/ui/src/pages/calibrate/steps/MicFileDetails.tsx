import type { ImportedMicInfo } from '@/lib/survey'
import { Segmented } from './shared'

/** What an imported calibration file said, and the chosen capsule orientation. */
export function MicFileDetails({
  imported,
  orientation,
  onChange,
}: {
  imported: ImportedMicInfo
  orientation: 0 | 30 | 90
  onChange: (orientation: 0 | 30 | 90) => void
}) {
  const fileOrientation = imported.orientation ?? 0
  const mismatch = fileOrientation !== orientation
  return (
    <div className="mt-2 space-y-2" data-testid="mic-file-details">
      <p
        className="nf-notice flex items-start gap-1.5 px-3 py-2 text-[11px] leading-4"
        data-tone="live"
        data-testid="survey-mic-imported"
      >
        {imported.model}
        {imported.serial ? ` · serial ${imported.serial}` : ''} · {imported.pointCount} points ·{' '}
        {imported.minHz}–{imported.maxHz} Hz. Saved with this profile.
      </p>
      <Segmented
        label="Microphone orientation"
        value={String(orientation) as '0' | '30' | '90'}
        options={[
          { value: '0', label: '0°' },
          { value: '30', label: '30°' },
          { value: '90', label: '90°' },
        ]}
        onChange={(value) => onChange(Number(value) as 0 | 30 | 90)}
      />
      <p
        className="font-mono text-[11px] leading-4"
        style={{
          color: mismatch ? 'var(--nf-color-feedback-warning)' : 'var(--nf-color-text-secondary)',
        }}
      >
        {mismatch
          ? `This file says ${fileOrientation}°, you chose ${orientation}°.`
          : `File says ${fileOrientation}° · capsule at the speaker pair.`}
      </p>
      <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
        Point the capsule at the centre of the speaker pair.
      </p>
    </div>
  )
}
