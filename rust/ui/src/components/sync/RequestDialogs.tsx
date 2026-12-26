import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { listNames, systemName } from '@/lib/sync'
import {
  syncAnswer,
  syncSignOutComputer,
  type JoinRequest,
  type SyncAccount,
  type SyncQuestion,
} from '@/lib/syncApi'
import { SixDigits, spokenDigits } from './JoinDialogs'
import { Announce, Name, Problem, Text, useAction, WaitButton } from './SyncParts'
import { closeSyncDialog } from './syncUi'

/** Another computer waits for the key. Both show the same number. */
export function AllowComputerDialog({
  request,
  onAnswer,
}: {
  request: Extract<JoinRequest, { step: 'compare' }>
  onAnswer: (same: boolean) => Promise<void>
}) {
  const answer = useAction()
  const { name, number } = request
  const system = systemName(request.platform)
  const say = (same: boolean) => void answer.run(() => onAnswer(same))
  return (
    <AccessibleDialog
      title={`Let ${name} in?`}
      description={`${system ? `${system}. ` : ''}It gets your profiles, EQs, microphone files and settings.`}
      onClose={() => say(false)}
      closeLabel="Close and do not let it in"
      // It opens by itself, so a click that was on its way must not answer it.
      closeOnOutsideClick={false}
      testId="sync-allow"
      widthClass="max-w-[460px]"
      footer={
        <>
          <WaitButton
            variant="secondary"
            data-autofocus
            waiting={answer.busy}
            onClick={() => say(false)}
          >
            No
          </WaitButton>
          <WaitButton waiting={answer.busy} onClick={() => say(true)}>
            Same number, let it in
          </WaitButton>
        </>
      }
    >
      <SixDigits number={number} />
      <div className="mt-4">
        <Text>
          <Name>{name}</Name> must show the same number. If it does not, or if you did not start
          this, choose No.
        </Text>
      </div>
      <Problem>{answer.error}</Problem>
      <Announce>{`The number here is ${spokenDigits(number)}.`}</Announce>
    </AccessibleDialog>
  )
}

/** Somebody else signed in to the account. */
export function NotMineDialog({
  computerId,
  account,
}: {
  computerId: string
  account: SyncAccount | null
}) {
  const stop = useAction()
  const go = async () => {
    if (await stop.run(() => syncSignOutComputer(computerId))) closeSyncDialog()
  }
  const password = account === null || account.signIn === 'password'
  return (
    <AccessibleDialog
      title="Not your computer?"
      description="Then somebody else can sign in to your account. They cannot read your data, because they do not have the key."
      onClose={closeSyncDialog}
      closeOnOutsideClick={false}
      testId="sync-not-mine"
      widthClass="max-w-[460px]"
      footer={
        <>
          <Button variant="secondary" onClick={closeSyncDialog}>
            Cancel
          </Button>
          <WaitButton data-autofocus waiting={stop.busy} onClick={() => void go()}>
            Sign it out
          </WaitButton>
        </>
      }
    >
      <ol className="flex list-decimal flex-col gap-2 pl-5 text-[12.5px] leading-[18px]">
        <li>Sign that computer out.</li>
        <li>
          {password
            ? 'Change your password: the owner of the server invites the same name again, and the link sets a new one. Your data stays.'
            : `Change your password at ${account.signIn}.`}
        </li>
      </ol>
      <Problem>{stop.error}</Problem>
    </AccessibleDialog>
  )
}

/** A decision that sync leaves to the person. Closing it decides nothing. */
export function QuestionDialog({
  question,
  onLater,
}: {
  question: SyncQuestion
  onLater: () => void
}) {
  const answer = useAction()
  const say = (choice: 'keep' | 'delete') => void answer.run(() => syncAnswer(question.id, choice))
  const inUse = question.kind === 'deleted_in_use'
  const title = inUse
    ? `Keep ${question.name} here?`
    : question.here
      ? `Delete ${question.count} things from this computer?`
      : `Delete ${question.count} things from your account?`
  return (
    <AccessibleDialog
      title={title}
      onClose={onLater}
      closeLabel="Decide later"
      // It opens by itself, so a click that was on its way must not close it.
      closeOnOutsideClick={false}
      testId="sync-question"
      widthClass="max-w-[480px]"
      footer={
        <>
          <WaitButton variant="secondary" waiting={answer.busy} onClick={() => say('delete')}>
            {inUse ? 'Delete here too' : 'Delete them'}
          </WaitButton>
          <WaitButton data-autofocus waiting={answer.busy} onClick={() => say('keep')}>
            {inUse ? 'Keep' : 'Keep them'}
          </WaitButton>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {inUse ? (
          <>
            <Text>
              It was deleted on <Name>{question.deletedBy}</Name>.{' '}
              {question.outputs.length > 0 && (
                <>
                  <Name>{listNames(question.outputs)}</Name>{' '}
                  {question.outputs.length === 1 ? 'plays' : 'play'} with it on this computer, so it
                  goes on until you choose.
                </>
              )}
            </Text>
            <Text>Keep puts it back on your other computers too.</Text>
          </>
        ) : (
          <>
            <Text>
              {question.here
                ? 'They were deleted on another computer, many at once. Neutrafi waits for your answer before it deletes them here.'
                : 'They are gone from this computer, many at once. Neutrafi waits for your answer before it deletes them on your other computers.'}
            </Text>
            <Text>
              {question.here
                ? 'Keep them puts them back on your other computers too.'
                : 'Keep them brings them back to this computer.'}
            </Text>
          </>
        )}
      </div>
      <Problem>{answer.error}</Problem>
    </AccessibleDialog>
  )
}
