import { useEffect, useState } from 'react'
import { Switch } from '@/components/ui/switch'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import { Row, messageOf } from './SettingsParts'

/** Settings › Privacy: the opt-in switch for online headphone search. */
export function OnlineSearchRow() {
  /** Null until the config is read. */
  const [enabled, setEnabled] = useState<boolean | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    getConfig().then(
      (snapshot) => setEnabled(snapshot.config.eq.online_search),
      (e: unknown) => setError(messageOf(e)),
    )
  }, [])

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    void subscribeConfigChanges((snapshot) => {
      if (!cancelled) setEnabled(snapshot.config.eq.online_search)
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
      const snapshot = await setConfigSection('eq', { online_search: checked })
      setEnabled(snapshot.config.eq.online_search)
      setError(null)
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Row
      label="Online headphone search"
      action={
        <Switch
          aria-label="Search for headphone corrections online"
          checked={enabled ?? false}
          disabled={busy || enabled === null}
          onCheckedChange={(checked) => void toggle(checked)}
          data-testid="online-search-switch"
        />
      }
    >
      Off by default. When on, Calibrate and Import EQ can search OPRA by Roon for corrections.
      Search downloads OPRA&apos;s list (about 1.3 MB) from opra.roonlabs.net. What you type stays
      on this computer.
      {error && (
        <span role="alert" className="block text-[var(--nf-color-feedback-danger)]">
          {error}
        </span>
      )}
    </Row>
  )
}
