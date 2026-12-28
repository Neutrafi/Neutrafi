import { VolumeX } from 'lucide-react'
import { EffectSetupNotice } from '@/components/EffectSetupNotice'
import { useNotHeard } from '@/hooks/useNotHeard'

/** Says why the sound does not follow this page right now (`useNotHeard`). */
export function NotHeardNotice({ effect }: { effect: string }) {
  const notHeard = useNotHeard(effect)
  if (!notHeard) return null
  if (notHeard.setup) {
    return (
      <div className="mt-3">
        <EffectSetupNotice missed={notHeard.missed} />
      </div>
    )
  }
  const { text, error, fix, busy } = notHeard

  return (
    <p role="status" className="nf-note mt-3" data-tone="warning" data-testid="not-heard-notice">
      <VolumeX aria-hidden="true" />
      <span>
        {text} {error && `${error} `}
        {fix && (
          <button
            type="button"
            disabled={busy}
            onClick={fix.run}
            className="font-semibold text-foreground hover:underline disabled:opacity-60"
          >
            {busy ? 'Starting…' : fix.label}
          </button>
        )}
      </span>
    </p>
  )
}
