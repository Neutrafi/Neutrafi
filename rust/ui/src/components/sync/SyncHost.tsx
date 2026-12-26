import { useEffect, useRef } from 'react'
import { useSync } from '@/hooks/useSync'
import { syncRequestAnswer, type SyncPhase, type SyncState } from '@/lib/syncApi'
import { useOnboarding } from '@/onboarding/onboardingStore'
import { BringDialog, OutputsDialog } from './BringDialogs'
import { LockedDialogs, StartNewDialog } from './JoinDialogs'
import { RecoveryKeyDialog } from './RecoveryKeyDialog'
import { AllowComputerDialog, NotMineDialog, QuestionDialog } from './RequestDialogs'
import { RestoreDialog, RestoreProblemDialog } from './RestoreDialog'
import { BrowserDialog, ServerDialog } from './ServerDialogs'
import {
  closeSyncDialog,
  openBackup,
  openSyncDialog,
  postponeQuestion,
  putOffStep,
  useSyncUi,
  type SyncDialog,
} from './syncUi'

type Say = (message: string) => void

/**
 * The dialogs of sync, over every page of the main window. What the app waits
 * for opens by itself: the next step of a sign-in, the number of another
 * computer, a question.
 */
export function SyncHost({ quiet, onMessage }: { quiet: boolean; onMessage: Say }) {
  const { state } = useSync()
  useSignInSteps(state, onMessage)
  useBackupDrop()
  if (!state) return null
  return (
    <>
      <CurrentDialog state={state} quiet={quiet} />
      <JoinRequestDialog state={state} onMessage={onMessage} />
    </>
  )
}

/** `quiet`: a measurement fills the window, so no question opens now. */
function CurrentDialog({ state, quiet }: { state: SyncState; quiet: boolean }) {
  const { dialog, putOff, held, postponed } = useSyncUi()
  const { wizardOpen } = useOnboarding()
  if (dialog) return <OpenDialog dialog={dialog} state={state} />

  const phase = held ?? state.phase
  const compares = phase.kind === 'locked' && phase.join !== null && 'number' in phase.join
  if (phase.kind !== putOff || compares) {
    if (phase.kind === 'signing_in') return <BrowserDialog phase={phase} />
    if (phase.kind === 'locked') return <LockedDialogs phase={phase} />
    if (phase.kind === 'first_contact') return <BringDialog phase={phase} />
  }

  const question = state.questions.find(({ id }) => !postponed.includes(id))
  if (!question || quiet || wizardOpen) return null
  return (
    <QuestionDialog
      key={question.id}
      question={question}
      onLater={() => postponeQuestion(question.id)}
    />
  )
}

function OpenDialog({ dialog, state }: { dialog: SyncDialog; state: SyncState }) {
  switch (dialog.kind) {
    case 'server':
      return <ServerDialog />
    case 'recovery_key':
      return <RecoveryKeyDialog first={dialog.first} />
    case 'start_new':
      return <StartNewDialog lost onBack={closeSyncDialog} />
    case 'outputs':
      return <OutputsDialog offers={dialog.offers} noticeId={dialog.noticeId} />
    case 'restore':
      return <RestoreDialog preview={dialog.preview} />
    case 'restore_problem':
      return <RestoreProblemDialog problem={dialog.problem} />
    case 'not_mine':
      return <NotMineDialog computerId={dialog.computerId} account={state.account} />
  }
}

/** Over whatever is open, because a person waits at the other computer. */
function JoinRequestDialog({ state, onMessage }: { state: SyncState; onMessage: Say }) {
  const request = state.joinRequests.find((entry) => entry.step === 'compare') ?? null
  const answered = useRef(false)
  const last = useRef(request)
  const id = request?.id
  useEffect(() => {
    // The other computer stopped, or its 10 minutes are over.
    if (last.current && last.current.id !== id) {
      if (!answered.current) onMessage(`${last.current.name} does not ask any more.`)
      answered.current = false
    }
    last.current = request
  }, [id, request, onMessage])

  if (!request) return null
  const answer = async (same: boolean) => {
    answered.current = true
    try {
      await syncRequestAnswer(request.id, same)
    } catch (error) {
      answered.current = false
      throw error
    }
    onMessage(
      same
        ? `${request.name} comes in as soon as the number is confirmed there too.`
        : `${request.name} was not let in.`,
    )
  }
  return <AllowComputerDialog key={request.id} request={request} onAnswer={answer} />
}

/** What follows a step by itself: the browser page after the address, the key after the first sign-in. */
function useSignInSteps(state: SyncState | null, onMessage: Say): void {
  const last = useRef<SyncPhase['kind'] | null>(null)
  const firstTime = useRef(false)
  const phase = state?.phase.kind ?? null
  const keySaved = state?.recoveryKeySaved === true
  useEffect(() => {
    const before = last.current
    last.current = phase
    if (before === null || phase === null || before === phase) return
    putOffStep(null)
    if (phase === 'signing_in') {
      firstTime.current = before === 'off'
      closeSyncDialog()
    }
    if (phase !== 'on') return
    onMessage('Sync is on.')
    // On a second computer the key is safe on the first one already.
    if (before === 'signing_in' && firstTime.current && !keySaved)
      openSyncDialog({ kind: 'recovery_key', first: true })
  }, [phase, keySaved, onMessage])
}

const BACKUP_FILE = /\.neutrafi-backup$/i
/** What a browser says about a file type it does not know. The name comes only with the drop. */
const MAYBE_BACKUP = ['', 'application/zip', 'application/octet-stream']

/** A backup file can be dropped anywhere on the window, also on a drop zone for other files. */
function useBackupDrop(): void {
  useEffect(() => {
    const onDragOver = (event: DragEvent) => {
      const items = [...(event.dataTransfer?.items ?? [])]
      if (!items.some((item) => item.kind === 'file' && MAYBE_BACKUP.includes(item.type))) return
      event.preventDefault()
      if (event.dataTransfer) event.dataTransfer.dropEffect = 'copy'
    }
    const onDrop = (event: DragEvent) => {
      const file = [...(event.dataTransfer?.files ?? [])].find(({ name }) => BACKUP_FILE.test(name))
      if (!file) return
      event.preventDefault()
      event.stopPropagation()
      // The zone under the pointer gets no drop, so it must hear that the file left.
      event.target?.dispatchEvent(new Event('dragleave', { bubbles: true }))
      void openBackup(file)
    }
    window.addEventListener('dragover', onDragOver, true)
    window.addEventListener('drop', onDrop, true)
    return () => {
      window.removeEventListener('dragover', onDragOver, true)
      window.removeEventListener('drop', onDrop, true)
    }
  }, [])
}
