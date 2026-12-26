import { useEffect, useId, useRef, useState, type FormEvent } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { checkTypedKey, computerWord, recoveryKeyProblem, spelled } from '@/lib/sync'
import {
  syncJoinAnswer,
  syncJoinAsk,
  syncSignOut,
  syncStartNew,
  syncUseRecoveryKey,
  type JoinHere,
  type SyncPhase,
} from '@/lib/syncApi'
import { formatCode } from '@/lib/utils'
import { Announce, Problem, Text, useAction, WaitButton } from './SyncParts'
import { openSyncDialog, putOffStep } from './syncUi'

/** Six digits to compare. A screen reader reads each of them by itself. */
export function SixDigits({ number }: { number: string }) {
  return (
    <p
      aria-hidden="true"
      className="text-center font-mono text-[40px] font-semibold leading-[48px] tabular-nums"
      data-testid="sync-number"
    >
      {formatCode(number)}
    </p>
  )
}

export const spokenDigits = (number: string) => spelled(formatCode(number))

/** This computer is signed in but has no key yet: the ways to get it. */
export function LockedDialogs({ phase }: { phase: Extract<SyncPhase, { kind: 'locked' }> }) {
  const [way, setWay] = useState<'wait' | 'key' | 'new'>('wait')
  const { join } = phase
  if (join?.step === 'compare' || join?.step === 'confirmed')
    return <SameNumberDialog join={join} />
  if (way === 'key') return <TypeKeyDialog onBack={() => setWay('wait')} />
  if (way === 'new') return <StartNewDialog onBack={() => setWay('wait')} />
  return <LetInDialog join={join} onWay={setWay} />
}

const ENDED = {
  timed_out: 'Nobody answered. Try again.',
  refused: 'The other computer said no. Try again if that was a mistake.',
  not_the_same:
    'Nothing was handed over. Somebody may be in between. Try again on another network.',
}

function LetInDialog({
  join,
  onWay,
}: {
  join: Extract<JoinHere, { step: 'waiting' | 'ended' }> | null
  onWay: (way: 'key' | 'new') => void
}) {
  const word = computerWord(useHostPermissions()?.platform)
  const ask = useAction()
  const cancel = useAction()
  const asked = useRef(join !== null)
  const { run } = ask
  useEffect(() => {
    // The page that waits for the other computers is open, so they may ask now.
    if (asked.current) return
    asked.current = true
    void run(syncJoinAsk)
  })
  const ended = join?.step === 'ended' ? ENDED[join.reason] : null
  const stopped = ended ?? ask.error
  return (
    <AccessibleDialog
      title={`Let this ${word} in`}
      description="You are signed in. Your data is locked, and only your computers have the key."
      onClose={() => putOffStep('locked')}
      closeLabel="Close and go on later"
      closeOnOutsideClick={false}
      testId="sync-let-in"
      footer={
        <WaitButton
          variant="secondary"
          waiting={cancel.busy}
          onClick={() => void cancel.run(syncSignOut)}
        >
          Cancel and sign out
        </WaitButton>
      }
    >
      <div className="nf-tile !rounded-[14px] p-4">
        <p className="text-[13px] font-semibold">Open Neutrafi on a computer that already syncs</p>
        <Text>It asks there whether to let this {word} in.</Text>
        {stopped ? (
          <>
            <Problem>{stopped}</Problem>
            <WaitButton
              data-autofocus
              size="sm"
              variant="secondary"
              className="mt-3"
              waiting={ask.busy}
              onClick={() => void ask.run(syncJoinAsk)}
            >
              Try again
            </WaitButton>
          </>
        ) : (
          <span className="nf-badge mt-2" data-tone="neutral">
            <span className="nf-badge-dot" aria-hidden="true" />
            <span className="truncate">Waiting for the other computer</span>
          </span>
        )}
      </div>
      <div className="mt-4 flex flex-wrap gap-2">
        <Button size="sm" variant="secondary" onClick={() => onWay('key')}>
          Use the recovery key…
        </Button>
        <Button size="sm" variant="secondary" onClick={() => onWay('new')}>
          I have neither…
        </Button>
      </div>
      <Problem>{cancel.error}</Problem>
      <Announce>{stopped ? '' : 'Waiting for the other computer.'}</Announce>
    </AccessibleDialog>
  )
}

function SameNumberDialog({
  join,
}: {
  join: Extract<JoinHere, { step: 'compare' | 'confirmed' }>
}) {
  const answer = useAction()
  const waiting = join.step === 'confirmed'
  const say = (same: boolean) => void answer.run(() => syncJoinAnswer(same))
  return (
    <AccessibleDialog
      title={waiting ? 'Answer on the other computer too' : 'Is it the same number?'}
      description={
        waiting
          ? 'You said that the number is the same. Now the other computer must say it too.'
          : 'Your other computer shows a number now. Compare it with this one.'
      }
      onClose={() => say(false)}
      closeLabel="Stop and hand nothing over"
      // It opens by itself, so a click that was on its way must not answer it.
      closeOnOutsideClick={false}
      testId="sync-same-number"
      widthClass="max-w-[460px]"
      footer={
        <>
          <WaitButton
            variant="secondary"
            data-autofocus
            waiting={answer.busy}
            onClick={() => say(false)}
          >
            {waiting ? 'Stop' : 'No, stop'}
          </WaitButton>
          {!waiting && (
            <WaitButton waiting={answer.busy} onClick={() => say(true)}>
              It is the same
            </WaitButton>
          )}
        </>
      }
    >
      <SixDigits number={join.number} />
      <div className="mt-4">
        <Text>
          The same number on both means that nobody sits in between.
          {!waiting && ' Answer on the other computer too.'}
        </Text>
      </div>
      <Problem>{answer.error}</Problem>
      <Announce>
        {waiting
          ? 'Waiting for the other computer.'
          : `The number here is ${spokenDigits(join.number)}.`}
      </Announce>
    </AccessibleDialog>
  )
}

function TypeKeyDialog({ onBack }: { onBack: () => void }) {
  const [typed, setTyped] = useState('')
  const unlock = useAction(recoveryKeyProblem)
  const field = useId()
  const check = checkTypedKey(typed)
  const go = (event: FormEvent) => {
    event.preventDefault()
    if (check.ready) void unlock.run(() => syncUseRecoveryKey(typed))
  }
  return (
    <AccessibleDialog
      title="Enter your recovery key"
      description="28 letters and digits. Spaces and dashes do not matter."
      onClose={onBack}
      closeLabel="Back"
      closeOnOutsideClick={false}
      testId="sync-type-key"
      footer={
        <>
          <Button variant="secondary" onClick={onBack}>
            Back
          </Button>
          <WaitButton
            type="submit"
            form={`${field}-form`}
            waiting={unlock.busy}
            disabled={!check.ready}
          >
            {unlock.busy ? 'Unlocking…' : 'Unlock'}
          </WaitButton>
        </>
      }
    >
      <form id={`${field}-form`} onSubmit={go}>
        <Input
          data-autofocus
          aria-label="Recovery key"
          aria-describedby={`${field}-state`}
          aria-invalid={check.wrong || unlock.error !== null || undefined}
          className="h-11 font-[family-name:var(--nf-font-code)] text-[15px] uppercase"
          autoCapitalize="characters"
          autoComplete="off"
          autoCorrect="off"
          spellCheck={false}
          // Room for spaces and dashes, and an end for a paste gone wrong.
          maxLength={200}
          value={typed}
          onChange={(event) => {
            setTyped(event.target.value)
            unlock.setError(null)
          }}
        />
      </form>
      <p
        id={`${field}-state`}
        className="mt-2 text-[12.5px] leading-[18px] text-[var(--nf-color-text-secondary)]"
      >
        {unlock.error ? '' : check.text}
      </p>
      <Problem>{unlock.error}</Problem>
      {/* Not after every character: only what is wrong, and that it is complete. */}
      <Announce>{check.wrong || check.ready ? check.text : ''}</Announce>
    </AccessibleDialog>
  )
}

/**
 * Empties the account and starts with a new key. `onBack` is there when this
 * computer has no key; else it is the way to change the key after a theft.
 */
export function StartNewDialog({ onBack, lost }: { onBack: () => void; lost?: boolean }) {
  const word = computerWord(useHostPermissions()?.platform)
  const start = useAction()
  const go = () =>
    start.run(async () => {
      await syncStartNew()
      openSyncDialog({ kind: 'recovery_key', first: true })
    })
  return (
    <AccessibleDialog
      title={lost ? 'Start with a new key?' : 'Start with an empty account?'}
      onClose={onBack}
      closeLabel="Back"
      closeOnOutsideClick={false}
      testId="sync-start-new"
      footer={
        <>
          <Button variant="secondary" data-autofocus onClick={onBack}>
            Back
          </Button>
          <WaitButton variant="destructive" waiting={start.busy} onClick={() => void go()}>
            {start.busy ? 'Starting…' : 'Empty the account'}
          </WaitButton>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Text>
          {lost
            ? `Do this when somebody else may have the key, for example after a computer was stolen. It empties the account and fills it again from this ${word}, with a new key.`
            : `Without the key nobody can open what is on the server, and we cannot either. You can empty the account and fill it again from this ${word}.`}
        </Text>
        <Text strong>
          Your computers keep everything they have. Each of them must be let in again.
        </Text>
        <p className="nf-note text-foreground" data-tone="warning">
          {lost
            ? 'Sign the stolen computer out first. It is in the list of computers.'
            : `If a computer that syncs still works, let this ${word} in from there instead.`}
        </p>
      </div>
      <Problem>{start.error}</Problem>
    </AccessibleDialog>
  )
}
