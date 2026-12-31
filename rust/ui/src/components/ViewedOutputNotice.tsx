import { Eye } from 'lucide-react'
import { useState } from 'react'
import { useOutputView } from '@/hooks/useOutputView'
import { messageOf } from '@/lib/utils'

const BUTTON = 'shrink-0 font-semibold text-foreground hover:underline'

/** Says that the window shows an output that is not the one you hear. */
export function ViewedOutputNotice() {
  const { live, shown, playing, view, listen } = useOutputView()
  const [error, setError] = useState<string | null>(null)
  if (live || !shown) return null
  return (
    <p role="status" className="nf-note mx-5 mt-3 items-center" data-testid="viewed-output-notice">
      <Eye aria-hidden="true" />
      <span className="min-w-0 flex-1">
        <strong className="font-semibold text-foreground">You are editing {shown.name}.</strong>{' '}
        {shown.group
          ? `It plays in the group ${shown.group}.`
          : playing
            ? `Sound plays on ${playing.name}.`
            : 'No output plays now.'}
        {!shown.connected && ` ${shown.name} is not connected.`}
        {error && ` ${error}`}
      </span>
      {shown.connected && !shown.group && (
        <button
          type="button"
          onClick={() => {
            setError(null)
            listen(shown.id).catch((caught: unknown) => setError(messageOf(caught)))
          }}
          className={BUTTON}
        >
          Listen here
        </button>
      )}
      <button type="button" onClick={() => view(null)} className={BUTTON}>
        {playing ? `Back to ${playing.name}` : 'Back'}
      </button>
    </p>
  )
}
