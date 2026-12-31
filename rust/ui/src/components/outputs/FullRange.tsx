import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { raiseFullRange, type AudioDevice, type OutputsState } from '@/lib/outputsApi'
import { messageOf } from '@/lib/utils'

/** The button beside the sentence about a second volume inside the device. */
export function FullRange({
  device,
  onState,
  onNotice,
}: {
  device: AudioDevice
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
}) {
  const [busy, setBusy] = useState(false)
  const [gained, setGained] = useState<number | null>(null)

  const press = async () => {
    setBusy(true)
    setGained(null)
    try {
      const used = await raiseFullRange(device.id)
      onState(used.state)
      setGained(used.gainedDb)
    } catch (error) {
      onNotice(messageOf(error))
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      {device.volumeHeldDb ? (
        <Button
          type="button"
          variant="secondary"
          size="sm"
          aria-label={`Use the full range of ${device.name}`}
          disabled={busy}
          onClick={() => void press()}
        >
          Use the full range
        </Button>
      ) : null}
      {gained !== null && (
        <span className="nf-meta w-full" role="status">
          The sound is as loud as before. You can now turn it up by {gained} dB more.
        </span>
      )}
    </>
  )
}
