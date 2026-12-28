import { useEffect, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { Mic, Smartphone } from 'lucide-react'
import { PairingSheet } from '@/components/remote/PairingSheet'
import { Button } from '@/components/ui/button'
import * as api from '@/lib/api'
import { defaultMic, loadMicLibrary } from '@/lib/micLibrary'
import type { CalibrateRoute } from '@/pages/calibrate/CalibrateOverview'

function Row({
  testId,
  icon,
  title,
  detail,
  compact,
  children,
}: {
  testId: string
  icon: ReactNode
  title: string
  detail: string
  compact: boolean
  children: ReactNode
}) {
  return (
    <div
      data-testid={testId}
      className={`nf-tile flex items-center gap-3 px-3 ${compact ? 'py-1.5' : 'py-3'}`}
    >
      <span
        className="nf-control flex h-9 w-9 shrink-0 items-center justify-center rounded-full"
        aria-hidden="true"
      >
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] font-semibold" title={title}>
          {title}
        </p>
        <p className="text-[12px] text-[var(--nf-color-text-secondary)]">{detail}</p>
      </div>
      {children}
    </div>
  )
}

/** The microphone and the phone a measurement can use. */
export function MeasureWith({
  onNavigate,
  compact,
}: {
  onNavigate: (route: CalibrateRoute) => void
  /** Smaller, under a measured room. */
  compact: boolean
}) {
  const [mic, setMic] = useState(() => defaultMic(loadMicLibrary()))
  useEffect(() => {
    const refresh = () => setMic(defaultMic(loadMicLibrary()))
    window.addEventListener('neutrafi:mics-changed', refresh)
    return () => window.removeEventListener('neutrafi:mics-changed', refresh)
  }, [])

  const [pairing, setPairing] = useState(false)
  const [connected, setConnected] = useState(false)
  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    const load = () => {
      void api
        .remoteStatus()
        .then((status) => {
          if (!cancelled) setConnected(status.connectedPhones > 0)
        })
        .catch(() => {
          // Without a status the row only offers pairing.
        })
    }
    load()
    void api
      .subscribeRemoteStatus(load)
      .then((off) => {
        if (cancelled) off()
        else unlisten = off
      })
      .catch(() => {
        // The browser preview has no event bridge.
      })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  return (
    <div
      className={`flex flex-col gap-2 ${compact ? 'mt-3' : 'mt-6 border-t pt-5'} border-[var(--nf-color-border-subtle)]`}
    >
      <h3 className="text-[12px] font-semibold text-[var(--nf-color-text-secondary)]">
        Measure with
      </h3>
      <Row
        testId="hub-mic"
        compact={compact}
        icon={<Mic className="h-4 w-4" />}
        title={mic ? mic.model : 'A measurement microphone'}
        detail={mic ? 'Default calibration file' : 'Optional calibration file'}
      >
        <Button variant="secondary" size="sm" onClick={() => onNavigate('microphones')}>
          {mic ? 'Change' : 'Add file'}
        </Button>
      </Row>
      <Row
        testId="hub-phone"
        compact={compact}
        icon={<Smartphone className="h-4 w-4" />}
        title="Your phone"
        detail={connected ? 'Phone connected' : 'Also shows each step at your seat'}
      >
        {/* Pairing turns Remote on, so the code shows only after the person asks. */}
        <Button variant="secondary" size="sm" onClick={() => setPairing(true)}>
          {connected ? 'Pair another' : 'Pair'}
        </Button>
      </Row>
      {pairing &&
        createPortal(
          <PairingSheet variant="pair" onClose={() => setPairing(false)} />,
          document.body,
        )}
    </div>
  )
}
