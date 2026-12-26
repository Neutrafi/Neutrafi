import { Problem, Text, useAction, WaitButton } from '@/components/sync/SyncParts'
import { openBackup, openSyncDialog, putOffStep } from '@/components/sync/syncUi'
import { Button } from '@/components/ui/button'
import { useSync } from '@/hooks/useSync'
import { holdingLines, isEmpty, listNames } from '@/lib/sync'
import { useOnboarding } from './onboardingStore'

/** Step 1 of setup, for a person who comes from another computer. */
export function AlreadyUse() {
  const { state } = useSync()
  const { brought } = useOnboarding().state
  const backup = useAction()
  const phase = state?.phase.kind
  const came = brought !== null && !isEmpty(brought)
  const unfinished = phase === 'locked' || phase === 'first_contact'

  const title = came
    ? 'Your sound is here'
    : unfinished
      ? 'Sync is not finished'
      : phase === 'on'
        ? 'Sync is on'
        : 'Already use Neutrafi on another computer?'
  const text = came
    ? `${listNames(holdingLines(brought))} came along. Setup does not ask for them again.`
    : unfinished
      ? 'You are signed in, but nothing came along yet.'
      : phase === 'on'
        ? 'Nothing came along, because the account was empty. What you set up here goes there.'
        : 'Sign in, or open a backup file, and your sound comes along.'
  return (
    <section
      aria-label="Another computer"
      className="nf-tile mt-4 flex flex-wrap items-center gap-x-4 gap-y-2 !rounded-[14px] p-4"
      data-testid="wizard-already-use"
    >
      <div role="status" className="min-w-0 flex-1 basis-60">
        <p className="text-[13px] font-semibold">{title}</p>
        <Text>{text}</Text>
      </div>
      {unfinished ? (
        <Button size="sm" variant="secondary" onClick={() => putOffStep(null)}>
          Go on…
        </Button>
      ) : (
        !came && (
          <div className="flex flex-wrap gap-2">
            <WaitButton
              size="sm"
              variant="secondary"
              waiting={backup.busy}
              onClick={() => void backup.run(() => openBackup())}
            >
              Backup file…
            </WaitButton>
            {phase !== 'on' && (
              <Button
                size="sm"
                variant="secondary"
                onClick={() => openSyncDialog({ kind: 'server' })}
              >
                Sign in…
              </Button>
            )}
          </div>
        )
      )}
      <Problem>{backup.error}</Problem>
    </section>
  )
}
