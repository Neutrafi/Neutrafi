import { useId, useState, type FormEvent } from 'react'
import { Check } from 'lucide-react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { addressProblem, listWays } from '@/lib/sync'
import {
  syncCancelSignIn,
  syncCheckServer,
  syncOpenBrowserAgain,
  syncSignIn,
  type ServerInfo,
  type SyncPhase,
} from '@/lib/syncApi'
import { Announce, GuideLink, Name, Problem, Text, useAction, WaitButton } from './SyncParts'
import { closeSyncDialog } from './syncUi'

const wayIn = (method: string) => (method === 'password' ? 'a password' : method)

/** The address of an own server: check it, then sign in to it. */
export function ServerDialog() {
  const [address, setAddress] = useState('')
  const [server, setServer] = useState<ServerInfo | null>(null)
  const check = useAction((error) => addressProblem(error, address))
  const signIn = useAction()
  const field = useId()
  const busy = check.busy || signIn.busy

  const change = (value: string) => {
    if (busy) return
    setAddress(value)
    setServer(null)
    check.setError(null)
    signIn.setError(null)
  }
  const go = (event: FormEvent) => {
    event.preventDefault()
    if (busy || address.trim() === '') return
    // The browser step takes over as soon as the app says that it is open.
    if (server) void signIn.run(() => syncSignIn(server.address))
    else
      void check.run(async () => {
        const found = await syncCheckServer(address)
        setServer(found)
        setAddress(found.address)
      })
  }

  const label = check.busy
    ? 'Checking…'
    : server
      ? signIn.busy
        ? 'Opening…'
        : 'Sign in'
      : check.error
        ? 'Try again'
        : 'Check'
  return (
    <AccessibleDialog
      title="Use your own server"
      description="The address of your Neutrafi sync server."
      onClose={closeSyncDialog}
      closeOnOutsideClick={false}
      testId="sync-server"
      footer={
        <>
          <Button variant="secondary" onClick={closeSyncDialog}>
            Cancel
          </Button>
          <WaitButton
            type="submit"
            form={`${field}-form`}
            waiting={busy}
            disabled={address.trim() === ''}
          >
            {label}
          </WaitButton>
        </>
      }
    >
      <form id={`${field}-form`} onSubmit={go} noValidate>
        <label htmlFor={field} className="text-[12px] font-semibold">
          Address
        </label>
        <Input
          id={field}
          data-autofocus
          className="mt-1.5 h-10"
          type="url"
          inputMode="url"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          placeholder="https://sync.example.com"
          value={address}
          aria-invalid={check.error ? true : undefined}
          onChange={(event) => change(event.target.value)}
        />
      </form>
      <div className="mt-3">
        {server ? (
          <div className="nf-tile flex items-start gap-3 !rounded-[14px] p-4">
            <Check
              className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-feedback-live)]"
              aria-hidden="true"
            />
            <div className="min-w-0">
              <p className="break-words text-[13px] font-semibold">
                <Name>{server.name}</Name>
              </p>
              <Text>
                Neutrafi Sync {server.version} · sign in with {listWays(server.signIn.map(wayIn))}
              </Text>
            </div>
          </div>
        ) : check.error ? (
          <Problem>{check.error}</Problem>
        ) : (
          <Text>
            No server yet? It is one small program or one Docker container. <GuideLink />
          </Text>
        )}
        <Problem>{signIn.error}</Problem>
      </div>
      <Announce>{server ? `Found ${server.name}. You can sign in.` : ''}</Announce>
    </AccessibleDialog>
  )
}

const ENDED = {
  timed_out: 'This took too long. Start again.',
  refused: 'You did not sign in. Nothing changed.',
  failed: 'The sign-in did not finish. Try again.',
}

/** The sign-in runs in the browser; the app goes on by itself. */
export function BrowserDialog({ phase }: { phase: Extract<SyncPhase, { kind: 'signing_in' }> }) {
  const open = useAction()
  const cancel = useAction()
  const { ended, serverName, address } = phase
  const busy = open.busy || cancel.busy
  const stop = () => void cancel.run(syncCancelSignIn)
  return (
    <AccessibleDialog
      title={ended ? 'You are not signed in' : 'Finish in your browser'}
      description={
        ended ? undefined : (
          <>
            The sign-in page of <Name>{serverName}</Name> is open there. Neutrafi goes on by itself.
          </>
        )
      }
      onClose={stop}
      closeLabel="Cancel the sign-in"
      closeOnOutsideClick={false}
      testId="sync-browser"
      widthClass="max-w-[460px]"
      footer={
        <>
          <WaitButton variant="secondary" waiting={busy} onClick={stop}>
            {ended ? 'Close' : 'Cancel'}
          </WaitButton>
          <WaitButton
            waiting={busy}
            data-autofocus
            onClick={() => void open.run(ended ? () => syncSignIn(address) : syncOpenBrowserAgain)}
          >
            {ended ? 'Try again' : 'Open browser again'}
          </WaitButton>
        </>
      }
    >
      {ended ? (
        <Text>{ENDED[ended]}</Text>
      ) : (
        <>
          <span className="nf-badge" data-tone="neutral">
            <span className="nf-badge-dot" aria-hidden="true" />
            Waiting for the browser
          </span>
          <div className="mt-3">
            <Text>No page? Open it again.</Text>
          </div>
        </>
      )}
      <Problem>{open.error ?? cancel.error}</Problem>
      <Announce>{ended ? ENDED[ended] : 'Waiting for the browser.'}</Announce>
    </AccessibleDialog>
  )
}
