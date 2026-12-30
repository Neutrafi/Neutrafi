import { useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { getConfig, openConfigFile, subscribeConfigChanges } from '@/lib/configApi'
import type { ConfigSnapshot } from '@/lib/configTypes'
import { REMINDER_CHOICES, reminderLabel, useReminderMonths } from '@/lib/reminder'
import { navigateTo } from '@/onboarding/navigation'
import { openWizard } from '@/onboarding/onboardingStore'
import { LaunchAtLoginRow } from './LaunchAtLoginRow'
import { Row, SettingsCard, SettingsPanel, messageOf } from './SettingsParts'
import { UpdatesCard } from './UpdatesCard'
import { VolumeKeysRow } from './VolumeKeysRow'
import { SOUND_UNAVAILABLE } from '@/lib/hostApi'

/** General: system audio, setup, volume keys, login item and preferences. */
export function GeneralPanel() {
  const { audio, busy, error, start, stop } = useSystemAudio()
  const perms = useHostPermissions()
  const [reminderMonths, setReminderMonths, reminderError] = useReminderMonths()
  return (
    <SettingsPanel id="general" title="General">
      <SettingsCard>
        <Row
          label="System audio"
          action={
            <Button
              size="sm"
              variant="secondary"
              disabled={busy || (!audio.running && (!perms?.liveCorrection || audio.measuring))}
              onClick={() => void (audio.running ? stop() : start())}
            >
              {audio.running ? 'Stop system audio' : 'Start system audio'}
            </Button>
          }
        >
          {perms === null
            ? 'Checking system audio…'
            : perms.liveCorrection === false
              ? SOUND_UNAVAILABLE
              : audio.starting || audio.measuring
                ? audio.message
                : (error ??
                  (audio.running
                    ? "Your computer's sound passes through Neutrafi. Stop it to hear the original sound."
                    : 'System audio is idle. Start it to hear your correction and EQ.'))}
        </Row>
        <Row
          label="Setup guide"
          action={
            <Button size="sm" variant="secondary" onClick={openWizard} data-testid="rerun-setup">
              Run setup again
            </Button>
          }
        >
          Choose your output, review permissions and decide how to correct your sound.
        </Row>
        <VolumeKeysRow />
        <LaunchAtLoginRow />
        <Row
          label="Re-measure reminder"
          action={
            <div className="nf-segmented" role="group" aria-label="Re-measure reminder">
              {REMINDER_CHOICES.map((months) => (
                <button
                  key={months}
                  type="button"
                  className="nf-segment"
                  aria-pressed={reminderMonths === months}
                  onClick={() => void setReminderMonths(months)}
                >
                  {reminderLabel(months)}
                </button>
              ))}
            </div>
          }
        >
          A reminder to measure your room again. Off never reminds you.
          {reminderError && (
            <span
              role="alert"
              data-testid="reminder-save-error"
              className="block text-[var(--nf-color-feedback-danger)]"
            >
              {reminderError}
            </span>
          )}
        </Row>
        <ConfigFileRow />
        <Row
          label="Theme, density, accent and contrast"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => navigateTo('settings', 'appearance')}
            >
              Open Appearance
            </Button>
          }
        >
          These live under Appearance.
        </Row>
      </SettingsCard>
      <UpdatesCard />
    </SettingsPanel>
  )
}

/** Settings › General: where the preferences file lives and any file error. */
function ConfigFileRow() {
  const [snapshot, setSnapshot] = useState<ConfigSnapshot | null>(null)
  const [openError, setOpenError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    void getConfig()
      .then((next) => {
        if (!cancelled) setSnapshot(next)
      })
      .catch((error: unknown) => {
        if (!cancelled) setOpenError(messageOf(error))
      })
    void subscribeConfigChanges((next) => {
      if (!cancelled) setSnapshot(next)
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  const open = async () => {
    try {
      await openConfigFile()
      setOpenError(null)
    } catch (error: unknown) {
      setOpenError(messageOf(error))
    }
  }

  const problem = snapshot?.error ?? null

  return (
    <Row
      label="Config file"
      action={
        <Button
          size="sm"
          variant="secondary"
          onClick={() => void open()}
          data-testid="open-config-file"
        >
          Open
        </Button>
      }
    >
      <span data-testid="config-path" className="font-mono text-[11px]">
        {snapshot?.path ?? '…'}
      </span>
      {problem && (
        <span
          role="alert"
          data-testid="config-error"
          className="block text-[var(--nf-color-feedback-danger)]"
        >
          {problem.message.startsWith('Line ') || problem.line === undefined
            ? problem.message
            : `Line ${problem.line}: ${problem.message}`}
        </span>
      )}
      {snapshot?.warnings.map((warning) => (
        <span
          key={warning.message}
          role="status"
          data-testid="config-warning"
          className="block text-[var(--nf-color-feedback-warning)]"
        >
          {warning.line === undefined
            ? warning.message
            : `Line ${warning.line}: ${warning.message}`}
        </span>
      ))}
      {openError && (
        <span role="alert" className="block text-[var(--nf-color-feedback-danger)]">
          {openError}
        </span>
      )}
    </Row>
  )
}
