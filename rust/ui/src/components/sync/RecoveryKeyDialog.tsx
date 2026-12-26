import { useCallback, useEffect, useRef, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { useSync } from '@/hooks/useSync'
import { spelled } from '@/lib/sync'
import { syncRecoveryKey, syncRecoveryKeySaved, syncSaveRecoveryKey } from '@/lib/syncApi'
import { Announce, Problem, Text, useAction, WaitButton } from './SyncParts'
import { closeSyncDialog } from './syncUi'

/**
 * Shows, copies and saves the recovery key. `first`: it opened by itself after
 * the first sign-in, so the key stays hidden until the person asks for it.
 * The key lives in this component only and goes away with it.
 */
export function RecoveryKeyDialog({ first }: { first: boolean }) {
  const [key, setKey] = useState<string | null>(null)
  const [said, setSaid] = useState('')
  const saved = useSync().state?.recoveryKeySaved === true
  const show = useAction()
  const action = useAction()
  const { run } = show
  const reveal = useCallback(() => void run(async () => setKey(await syncRecoveryKey())), [run])
  const opened = useRef(first)
  useEffect(() => {
    // From Settings the person pressed Show already.
    if (opened.current) return
    opened.current = true
    reveal()
  })

  const copy = () =>
    action.run(async () => {
      if (!key) return
      try {
        await navigator.clipboard.writeText(key)
      } catch {
        throw new Error('Copying did not work. Select the key and copy it by hand.')
      }
      await syncRecoveryKeySaved()
      setSaid('Copied. Keep it where you find it again.')
    })
  const save = () =>
    action.run(async () => {
      if (await syncSaveRecoveryKey()) setSaid('Saved. Keep the file where you find it again.')
    })
  // Whoever sees the key and presses Done has written it down.
  const done = () =>
    void action
      .run(async () => {
        if (!saved) await syncRecoveryKeySaved()
      })
      .then((ok) => ok && closeSyncDialog())

  const groups = key?.split(/[\s-]+/) ?? []
  return (
    <AccessibleDialog
      title={first ? 'Save your recovery key' : 'Recovery key'}
      description="Your data is locked with this key before it leaves this computer."
      onClose={closeSyncDialog}
      closeLabel={saved ? 'Close' : 'Later'}
      closeOnOutsideClick={false}
      testId="sync-recovery-key"
      footer={
        <>
          {!saved && (
            <Button variant="secondary" onClick={closeSyncDialog}>
              Later
            </Button>
          )}
          <WaitButton waiting={action.busy} disabled={!saved && key === null} onClick={done}>
            Done
          </WaitButton>
        </>
      }
    >
      <div className="nf-tile flex min-h-[92px] flex-col items-center justify-center gap-2 !rounded-[14px] p-4">
        {key ? (
          <>
            <p
              className="select-text text-center font-[family-name:var(--nf-font-code)] text-[19px] font-semibold leading-[30px]"
              aria-hidden="true"
              data-testid="recovery-key"
            >
              {groups.slice(0, 4).join(' ')}
              <br />
              {groups.slice(4).join(' ')}
            </p>
            <p className="sr-only">Recovery key: {spelled(key)}</p>
          </>
        ) : (
          <>
            <p className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
              Show it when nobody else looks at your screen.
            </p>
            <WaitButton data-autofocus variant="secondary" waiting={show.busy} onClick={reveal}>
              {show.error ? 'Try again' : 'Show the key'}
            </WaitButton>
          </>
        )}
      </div>
      <Problem>{show.error}</Problem>
      <div className="mt-3 flex flex-wrap items-center gap-2">
        {key && (
          <WaitButton
            data-autofocus
            size="sm"
            variant="secondary"
            waiting={action.busy}
            onClick={() => void copy()}
          >
            Copy
          </WaitButton>
        )}
        <WaitButton size="sm" variant="secondary" waiting={action.busy} onClick={() => void save()}>
          Save to a file…
        </WaitButton>
        <p role="status" className="min-w-0 text-[12px]">
          {said}
        </p>
      </div>
      <Problem>{action.error}</Problem>
      <div className="mt-4">
        <Text>
          You need it only when no other computer of yours can let a new one in. Nobody can look it
          up for you. It is always here: Settings › Sync › Recovery key.
        </Text>
      </div>
      <Announce>{key ? 'The key is shown.' : ''}</Announce>
    </AccessibleDialog>
  )
}
