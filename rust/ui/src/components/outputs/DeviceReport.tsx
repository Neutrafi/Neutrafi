import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { openDeviceReportIssue, saveDeviceReport, type DeviceReportFile } from '@/lib/deviceReport'
import type { AudioDevice } from '@/lib/outputsApi'

/** Saves what a USB device says about itself, for adding support for it. */
export function DeviceReport({ device }: { device: AudioDevice }) {
  const [busy, setBusy] = useState(false)
  const [saved, setSaved] = useState<DeviceReportFile | null>(null)
  const [error, setError] = useState<string | null>(null)

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true)
    setError(null)
    try {
      await work()
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="flex w-full flex-wrap items-center gap-x-3 gap-y-2">
      <Button
        type="button"
        variant="secondary"
        size="sm"
        aria-label={`Save device report… for ${device.name}`}
        disabled={busy || !device.connected}
        onClick={() =>
          void run(async () => {
            const file = await saveDeviceReport(device.id)
            if (file) setSaved(file)
          })
        }
      >
        Save device report…
      </Button>
      <span className="nf-meta min-w-[220px] flex-1">
        A text file with what this device says about itself over USB, without its serial number.
        Neutrafi does not send it.
      </span>
      {saved && (
        <>
          <span className="nf-meta w-full break-all" role="status">
            Saved to {saved.path}. Attach this file to the issue.
          </span>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled={busy}
            onClick={() => void run(() => openDeviceReportIssue(saved.issueUrl))}
          >
            Report device on GitHub
          </Button>
        </>
      )}
      {error && (
        <span className="nf-meta w-full" role="alert">
          {error}
        </span>
      )}
    </div>
  )
}
