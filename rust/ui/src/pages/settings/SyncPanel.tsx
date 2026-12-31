import { useState } from 'react'
import {
  AlertTriangle,
  Check,
  Info,
  Lock,
  Pause,
  RefreshCw,
  Unplug,
  XCircle,
  type LucideIcon,
} from 'lucide-react'
import { GuideLink, Problem, Text, useAction, WaitButton } from '@/components/sync/SyncParts'
import { openSyncDialog, putOffStep } from '@/components/sync/syncUi'
import { Button } from '@/components/ui/button'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { retrySync, useSync } from '@/hooks/useSync'
import { hostAppInfo, hostOpenUrl } from '@/lib/hostApi'
import { computerWord, statusView, type StatusView } from '@/lib/sync'
import {
  syncJoinAsk,
  syncNow,
  syncSetKinds,
  syncSignIn,
  syncSignOut,
  type SyncState,
} from '@/lib/syncApi'
import { Row, SettingsCard, SettingsPanel } from './SettingsParts'
import { AccountCard, BackupRow, ComputersCard, KindsCard, RowIcon } from './SyncCards'
import { DeletedDialog, FailedDialog } from './SyncPanelDialogs'

/** Settings › Sync. The first card is always the status. */
export function SyncPanel() {
  const { state, error } = useSync()
  return (
    <SettingsPanel
      id="sync"
      title="Sync"
      intro="Keep your profiles, EQs and settings the same on all your computers. Neutrafi works the same without it."
    >
      {state ? (
        <SyncCards state={state} />
      ) : (
        <SettingsCard>
          {error ? (
            <>
              <Problem>{error}</Problem>
              <Button size="sm" variant="secondary" className="mt-3" onClick={retrySync}>
                Try again
              </Button>
            </>
          ) : (
            <Text>Reading the state of sync…</Text>
          )}
        </SettingsCard>
      )}
    </SettingsPanel>
  )
}

function SyncCards({ state }: { state: SyncState }) {
  switch (state.phase.kind) {
    case 'off':
    case 'signing_in':
      return <SyncOff />
    case 'locked':
    case 'first_contact':
      return <SyncUnfinished state={state} />
    case 'on':
      return (
        <>
          <StatusCard state={state} />
          <KindsCard state={state} />
          <ComputersCard state={state} />
          <AccountCard state={state} />
        </>
      )
  }
}

const WHAT = [
  {
    stays: false,
    label: 'Your sound',
    text: 'Profiles with their targets, your EQs, microphone files, and the sound of each output to take over on another computer.',
  },
  {
    stays: false,
    label: 'App settings',
    text: 'Appearance, reminders and the volume display. Shortcuts, app lists and ducking only go to computers with the same system.',
  },
  {
    stays: true,
    label: 'Stays on this computer',
    text: 'Volume, routes and format, recordings, paired phones and permissions.',
  },
]

function SyncOff() {
  return (
    <>
      <SettingsCard>
        <Row
          label="Sync through your own server"
          action={
            <Button size="sm" onClick={() => openSyncDialog({ kind: 'server' })}>
              Use your own server…
            </Button>
          }
        >
          A small program on a computer of yours or a rented one. It stores your data but cannot
          read it. <GuideLink />
        </Row>
      </SettingsCard>
      <SettingsCard title="What syncs">
        {WHAT.map(({ label, text, stays }) => (
          <Row
            key={label}
            label={label}
            icon={<RowIcon icon={stays ? Lock : Check} tone={stays ? 'neutral' : 'live'} />}
          >
            {text}
          </Row>
        ))}
      </SettingsCard>
      <SettingsCard>
        <BackupRow label="Without an account">
          Save everything to one file and open it on the other computer.
        </BackupRow>
      </SettingsCard>
    </>
  )
}

/** Signed in, but the steps to the end were put off. */
function SyncUnfinished({ state }: { state: SyncState }) {
  const word = computerWord(useHostPermissions()?.platform)
  const signOut = useAction()
  const locked = state.phase.kind === 'locked'
  return (
    <SettingsCard>
      <Row
        icon={<RowIcon icon={Lock} tone="warning" />}
        label={locked ? `This ${word} is not let in yet` : 'One question is open'}
        action={
          <>
            <WaitButton
              size="sm"
              variant="secondary"
              waiting={signOut.busy}
              onClick={() => void signOut.run(syncSignOut)}
            >
              Sign out
            </WaitButton>
            <Button size="sm" onClick={() => putOffStep(null)}>
              Go on…
            </Button>
          </>
        }
      >
        {locked
          ? 'You are signed in, but it does not have the key. Nothing syncs here.'
          : 'You are signed in. Nothing syncs here until you say what to do with both sides.'}
      </Row>
      <Problem>{signOut.error}</Problem>
    </SettingsCard>
  )
}

const ICONS: Record<StatusView['icon'], LucideIcon> = {
  done: Check,
  syncing: RefreshCw,
  offline: Unplug,
  warning: AlertTriangle,
  locked: Lock,
  paused: Pause,
  info: Info,
  error: XCircle,
}

function StatusCard({ state }: { state: SyncState }) {
  const word = computerWord(useHostPermissions()?.platform)
  const [open, setOpen] = useState<'deleted' | 'failed' | null>(null)
  const action = useAction()
  const view = statusView(state, word)
  if (!view || state.phase.kind !== 'on') return null
  const { status } = state.phase

  const act = async (what: NonNullable<StatusView['action']>['do']) => {
    switch (what) {
      case 'sync_now':
        return syncNow()
      case 'sign_in':
        return syncSignIn(state.account?.address ?? '')
      case 'let_in':
        return syncJoinAsk()
      case 'turn_on':
        return syncSetKinds(true, state.appSettings)
      case 'show_failed':
        return setOpen('failed')
      case 'update':
        return hostOpenUrl(`${(await hostAppInfo()).sourceUrl}/releases`)
    }
  }
  const { action: next } = view
  return (
    <SettingsCard data-testid="sync-status">
      <Row
        icon={<RowIcon icon={ICONS[view.icon]} tone={view.tone} />}
        label={view.title}
        action={
          <>
            {status.kind !== 'signed_out' && status.kind !== 'key_changed' && (
              <Button size="sm" variant="secondary" onClick={() => setOpen('deleted')}>
                Recently deleted
              </Button>
            )}
            {next && (
              <WaitButton
                size="sm"
                variant={view.tone === 'live' ? 'secondary' : 'default'}
                waiting={action.busy}
                onClick={() => void action.run(() => act(next.do))}
              >
                {next.label}
              </WaitButton>
            )}
          </>
        }
      >
        {view.text}
        {/* Only what changed is announced, not each step or the time of the last sync. */}
        <span role="status" className="sr-only">
          {status.kind === 'syncing' ? 'Syncing…' : view.title}
        </span>
      </Row>
      <Problem>{action.error}</Problem>
      {open === 'deleted' && <DeletedDialog onClose={() => setOpen(null)} />}
      {open === 'failed' && status.kind === 'some_failed' && (
        <FailedDialog failed={status.failed} onClose={() => setOpen(null)} />
      )}
    </SettingsCard>
  )
}
