import { EffectSetupNotice } from '@/components/EffectSetupNotice'
import { Button } from '@/components/ui/button'
import type { NotHeard } from '@/hooks/useNotHeard'
import { useOutputView } from '@/hooks/useOutputView'
import { playingName, type EmulationControls } from '@/lib/emulation'

/** What you hear and on which output, or why the page is not heard. */
export function StatusBar({
  controls,
  notHeard,
}: {
  controls: EmulationControls
  notHeard: NotHeard | null
}) {
  const view = useOutputView()
  const output = view.playing?.name ?? 'your output'
  const { device, mono, solo, reference } = controls
  const name = device === null ? 'your sound' : playingName(controls)
  const how = [mono && 'in mono', solo !== 'both' && `${solo} channel only`]
    .filter(Boolean)
    .map((part) => `, ${part}`)
    .join('')
  const sentence = `You hear ${name} on ${output}${how}.`
  const changed = device !== null || mono || solo !== 'both' || reference

  return (
    <div
      data-bottom-bar
      data-testid="emulation-status"
      className="nf-card sticky bottom-3 z-10 flex min-h-[52px] flex-wrap items-center gap-x-3 gap-y-1.5 !rounded-[26px] !bg-[var(--nf-color-surface-overlay)] py-2 pl-5 pr-3 backdrop-blur-xl"
    >
      {notHeard?.setup ? (
        <div className="min-w-0 flex-1 [&>*]:!mb-0">
          <EffectSetupNotice missed={notHeard.missed} />
        </div>
      ) : (
        <>
          <span
            aria-hidden="true"
            className="h-2 w-2 shrink-0 rounded-full"
            style={{
              background: `var(--nf-color-feedback-${notHeard ? 'warning' : 'live'})`,
            }}
          />
          {notHeard ? (
            <>
              <p role="status" className="min-w-0 flex-1 text-[13px] font-semibold">
                {notHeard.text} {notHeard.error}
              </p>
              {notHeard.fix && (
                <Button className="px-7" disabled={notHeard.busy} onClick={notHeard.fix.run}>
                  {notHeard.busy ? 'Starting…' : notHeard.fix.label}
                </Button>
              )}
            </>
          ) : (
            <>
              <p role="status" className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-2.5">
                <span title={sentence} className="min-w-0 truncate text-[13px] font-semibold">
                  {sentence}
                </span>
                {changed && (
                  <span className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
                    Ends when you leave Emulation.
                    {!view.live && view.playing && ` Emulation is for the output that plays.`}
                  </span>
                )}
              </p>
              <span className="flex items-center gap-1.5 text-[12.5px] text-[var(--nf-color-text-secondary)]">
                <kbd className="nf-keycap">←</kbd>
                <kbd className="nf-keycap">→</kbd>
                switch device
              </span>
            </>
          )}
        </>
      )}
    </div>
  )
}
