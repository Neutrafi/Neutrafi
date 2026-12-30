import { useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { UpdateButtons, UpdateProgress } from '@/components/update/UpdateParts'
import { useUpdate } from '@/hooks/useUpdate'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import type { UpdateStatus } from '@/lib/updatesApi'
import { Row, SettingsCard, messageOf } from './SettingsParts'

/** The last check and its result, in words. */
function lastCheck(status: UpdateStatus): string {
  if (status.checking) return 'Checking for a new version…'
  if (status.checkedAt === null) return 'Not checked yet.'
  const when = new Date(status.checkedAt * 1000).toLocaleString(undefined, {
    dateStyle: 'medium',
    timeStyle: 'short',
  })
  const result =
    status.error ??
    (status.available
      ? `Neutrafi ${status.available} is available.`
      : 'This is the newest version.')
  return `Last check, ${when}: ${result}`
}

/** Settings › General: the version, the check and its switch. */
export function UpdatesCard() {
  const update = useUpdate()
  const { status } = update
  return (
    <SettingsCard title="Updates" data-testid="updates-card">
      <Row
        label={status ? `Neutrafi ${status.currentVersion}` : 'Neutrafi'}
        action={
          <Button
            size="sm"
            variant="secondary"
            disabled={!status || status.checking || status.installing !== null}
            onClick={() => void update.check()}
          >
            {status?.checking ? 'Checking…' : 'Check now'}
          </Button>
        }
      >
        <span role="status" className="block">
          {status ? lastCheck(status) : 'Reading…'}
        </span>
        <UpdateProgress update={update} />
        {status?.available && !status.installing && (
          <span className="mt-1.5 flex flex-wrap gap-2">
            <UpdateButtons update={update} />
          </span>
        )}
      </Row>
      <AutomaticCheckRow />
    </SettingsCard>
  )
}

function AutomaticCheckRow() {
  /** Null until the config is read. */
  const [enabled, setEnabled] = useState<boolean | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    getConfig().then(
      (snapshot) => {
        if (!cancelled) setEnabled(snapshot.config.updates.check)
      },
      (e: unknown) => {
        if (!cancelled) setError(messageOf(e))
      },
    )
    void subscribeConfigChanges((snapshot) => {
      if (!cancelled) setEnabled(snapshot.config.updates.check)
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  const toggle = async (checked: boolean) => {
    setBusy(true)
    try {
      const snapshot = await setConfigSection('updates', { check: checked })
      setEnabled(snapshot.config.updates.check)
      setError(null)
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Row
      label="Check for updates automatically"
      action={
        <Switch
          aria-label="Check for updates automatically"
          checked={enabled ?? false}
          disabled={busy || enabled === null}
          onCheckedChange={(checked) => void toggle(checked)}
          data-testid="update-check-switch"
        />
      }
    >
      Asks GitHub when Neutrafi starts, at most once a day. Nothing is installed without your click.
      {error && (
        <span role="alert" className="block text-[var(--nf-color-feedback-danger)]">
          {error}
        </span>
      )}
    </Row>
  )
}
