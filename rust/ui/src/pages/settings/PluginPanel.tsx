import { TriangleAlert } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import { useCorrection, type CorrectionContextValue } from '@/hooks/useCorrection'
import { hostPluginStatus, isHostSimulated, type PluginStatus } from '@/lib/hostApi'
import { Row, SettingsCard, SettingsPanel, messageOf } from './SettingsParts'

const FORMATS = ['AU', 'VST3', 'CLAP'] as const

/** Neutrafi on plus an installed plugin may correct twice. */
export function hasPluginConflict(systemwideOn: boolean, status: PluginStatus | null): boolean {
  return systemwideOn && (status?.installed.length ?? 0) > 0
}

/** The main switch when mounted inside the app; null in isolation. */
function useOptionalCorrection(): CorrectionContextValue | null {
  try {
    return useCorrection()
  } catch {
    return null
  }
}

export function PluginPanel() {
  const correction = useOptionalCorrection()
  const [status, setStatus] = useState<PluginStatus | null>(null)
  const [error, setError] = useState<string | null>(null)

  const scan = useCallback(
    () =>
      hostPluginStatus()
        .then((next) => {
          setStatus(next)
          setError(null)
        })
        .catch((e: unknown) => setError(messageOf(e))),
    [],
  )
  useEffect(() => {
    void scan()
  }, [scan])

  const conflict = hasPluginConflict(correction?.enabled ?? false, status)
  // Outside macOS the VST3 holds no sound processing: it loads the CLAP.
  const vst3WithoutClap =
    status !== null &&
    (status.platform === 'windows' || status.platform === 'linux') &&
    status.installed.some((item) => item.format === 'VST3') &&
    !status.installed.some((item) => item.format === 'CLAP')

  return (
    <SettingsPanel
      id="plugin"
      title="Plugin"
      intro="The Neutrafi plugin puts the same correction inside your music software."
    >
      {conflict && (
        <div
          role="alert"
          data-testid="plugin-conflict"
          data-tone="warning"
          className="nf-notice flex flex-wrap items-start gap-3 p-4"
        >
          <TriangleAlert
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-feedback-warning)]"
            aria-hidden="true"
          />
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-semibold">Correction may be applied twice</p>
            <p className="mt-0.5 text-[12px] leading-[18px]">
              Neutrafi is on and the plugin is installed. Sound that passes through both gets the
              correction twice, which can sound too bright or boomy. Turn Neutrafi off while you use
              the plugin, or keep the plugin bypassed. Neutrafi will not change this on its own.
            </p>
          </div>
          <Button
            size="sm"
            onClick={() => correction?.setEnabled(false)}
            data-testid="plugin-turn-off-systemwide"
          >
            Turn Neutrafi off
          </Button>
        </div>
      )}

      <SettingsCard title="Installed formats">
        {isHostSimulated() && (
          <p className="nf-mock-only nf-meta mb-2" data-testid="plugin-simulated">
            Browser preview: the install scan is simulated.
          </p>
        )}
        {status === null && !error && <p className="text-[12px]">Scanning…</p>}
        {status &&
          FORMATS.map((format) => {
            const found = status.installed.filter((item) => item.format === format)
            // AU exists on macOS only.
            const hidden =
              format === 'AU' &&
              found.length === 0 &&
              status.platform !== 'macos' &&
              !isHostSimulated()
            if (hidden) return null
            return (
              <Row key={format} label={format}>
                <span data-testid={`plugin-format-${format}`}>
                  {found.length > 0
                    ? `Installed${found.length > 1 ? ` (${found.length})` : ''}`
                    : 'Not installed'}
                </span>
                {found.map((item) => (
                  <span key={item.path} className="block break-all font-mono text-[11px]">
                    {item.path} · {item.scope}
                  </span>
                ))}
              </Row>
            )
          })}
        {vst3WithoutClap && (
          <p role="alert" className="mt-2 text-[12px] text-[var(--nf-color-feedback-danger)]">
            The VST3 plugin needs the CLAP plugin, which was not found. Your music software cannot
            load the VST3 without it. Install both, then scan again.
          </p>
        )}
        {status && status.installed.length === 0 && (
          <p className="mt-2 text-[12px] text-[var(--nf-color-text-secondary)]">
            No Neutrafi plugin was found. Neutrafi cannot install it for you yet. Build it from
            source as the guide describes, then scan again.
          </p>
        )}
        <div className="mt-3">
          <Button size="sm" variant="secondary" onClick={() => void scan()}>
            Scan again
          </Button>
        </div>
        {error && (
          <p role="alert" className="mt-2 text-[12px] text-[var(--nf-color-feedback-danger)]">
            {error}
          </p>
        )}
      </SettingsCard>

      {status && (
        <SettingsCard title="Where Neutrafi looks">
          <ul className="flex flex-col gap-0.5" data-testid="plugin-scan-paths">
            {status.scannedPaths.map((path) => (
              <li key={path} className="break-all font-mono text-[11px]">
                {path}
              </li>
            ))}
          </ul>
        </SettingsCard>
      )}
    </SettingsPanel>
  )
}
