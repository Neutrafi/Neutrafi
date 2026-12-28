import { Volume2 } from 'lucide-react'
import { NotHeardNotice } from '@/components/NotHeardNotice'
import { useOutputView } from '@/hooks/useOutputView'

/** Says plainly whether a check is heard right now, and where. */
export function EmulationLiveNote({ live, active }: { live: boolean; active: boolean }) {
  const view = useOutputView()
  if (!live) return <NotHeardNotice effect="checks are not heard" />
  return (
    <p
      role="status"
      className="nf-note mt-3"
      data-tone={active ? 'live' : undefined}
      data-testid="emulation-live-note"
    >
      <Volume2 aria-hidden="true" />
      {active ? 'Check active · you hear the simulated sound' : 'No check active'}
      {!view.live && view.playing && ` · Checks are for ${view.playing.name}, which plays`}
    </p>
  )
}
