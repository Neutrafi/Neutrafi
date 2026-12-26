import { useState, type ReactNode } from 'react'
import { Laptop, type LucideIcon } from 'lucide-react'
import { Name, Problem, useAction, WaitButton } from '@/components/sync/SyncParts'
import { openBackup, openSyncDialog } from '@/components/sync/syncUi'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import { formatAge } from '@/lib/survey/storage'
import { megabytes, systemName } from '@/lib/sync'
import {
  backupSave,
  syncSetKinds,
  type SavedBackup,
  type SyncComputer,
  type SyncState,
} from '@/lib/syncApi'
import { cn } from '@/lib/utils'
import { Row, SettingsCard } from './SettingsParts'
import {
  AppSettingsDialog,
  DeleteAccountDialog,
  SignOutComputerDialog,
  SignOutDialog,
} from './SyncPanelDialogs'

const TONES = {
  live: 'text-[var(--nf-color-feedback-live)]',
  warning: 'text-[var(--nf-color-feedback-warning)]',
  danger: 'text-[var(--nf-color-feedback-danger)]',
  neutral: 'text-[var(--nf-color-text-secondary)]',
}

export function RowIcon({ icon: Icon, tone }: { icon: LucideIcon; tone: keyof typeof TONES }) {
  return <Icon className={cn('mt-0.5 h-4 w-4 shrink-0', TONES[tone])} aria-hidden="true" />
}

/** What syncs on this computer. */
export function KindsCard({ state }: { state: SyncState }) {
  const [asking, setAsking] = useState(false)
  const { busy, error, run } = useAction()
  const { yourSound, appSettings } = state
  const set = (sound: boolean, settings: boolean) => {
    if (!busy) void run(() => syncSetKinds(sound, settings))
  }
  return (
    <SettingsCard title="Sync on this computer">
      <Row
        label="Your sound"
        action={
          <Switch
            aria-label="Sync your sound"
            checked={yourSound}
            onCheckedChange={(on) => set(on, appSettings)}
          />
        }
      >
        Profiles, targets, EQs, microphone files and the sound of each output.
      </Row>
      <Row
        label="App settings"
        action={
          <Switch
            aria-label="Sync app settings"
            checked={appSettings}
            // Turning it on takes the settings of the account, so it asks first.
            onCheckedChange={(on) => (on ? setAsking(true) : set(yourSound, false))}
          />
        }
      >
        Appearance, reminders, volume display, shortcuts and app lists.
      </Row>
      <Problem>{error}</Problem>
      {asking && <AppSettingsDialog yourSound={yourSound} onClose={() => setAsking(false)} />}
    </SettingsCard>
  )
}

export function ComputersCard({ state: { phase, computers } }: { state: SyncState }) {
  const [leaving, setLeaving] = useState<SyncComputer | null>(null)
  // The server listens to this computer only while it is signed in.
  const signedOut = phase.kind === 'on' && phase.status.kind === 'signed_out'
  return (
    <SettingsCard title="Computers">
      {computers.map((computer) => {
        const { id, name, platform, lastSeenAtMs } = computer
        const seen = computer.this
          ? signedOut
            ? 'signed out'
            : 'signed in'
          : `last synced ${formatAge(lastSeenAtMs)}`
        return (
          <Row
            key={id}
            icon={<RowIcon icon={Laptop} tone="neutral" />}
            label={
              <>
                <Name>{name ?? 'New computer'}</Name>
                {computer.this && (
                  <span className="ml-2 inline-block rounded-full border border-[var(--nf-color-border-default)] px-2 text-[11px] font-medium leading-[18px]">
                    This computer
                  </span>
                )}
              </>
            }
            action={
              computer.this || signedOut ? undefined : (
                <Button
                  size="sm"
                  variant="secondary"
                  aria-label={`Sign out ${name ?? 'the new computer'}`}
                  onClick={() => setLeaving(computer)}
                >
                  Sign out
                </Button>
              )
            }
          >
            {[systemName(platform), name === null ? 'its name comes with its first sync' : seen]
              .filter(Boolean)
              .join(' · ')}
          </Row>
        )
      })}
      {leaving && <SignOutComputerDialog computer={leaving} onClose={() => setLeaving(null)} />}
    </SettingsCard>
  )
}

export function BackupRow({ label, children }: { label: string; children: ReactNode }) {
  const [saved, setSaved] = useState<SavedBackup | null>(null)
  const { busy, error, run } = useAction()
  const save = () =>
    run(async () => {
      setSaved(null)
      setSaved(await backupSave())
    })
  return (
    <>
      <Row
        label={label}
        action={
          <>
            <WaitButton
              size="sm"
              variant="secondary"
              waiting={busy}
              onClick={() => void run(() => openBackup())}
            >
              Restore…
            </WaitButton>
            <WaitButton size="sm" variant="secondary" waiting={busy} onClick={() => void save()}>
              Back up…
            </WaitButton>
          </>
        }
      >
        {children} The file is not encrypted, so keep it in a safe place.
        <p role="status" className="select-text">
          {saved && `Saved to ${saved.path}`}
        </p>
      </Row>
      <Problem>{error ?? saved?.missing.join(' ') ?? null}</Problem>
    </>
  )
}

export function AccountCard({ state }: { state: SyncState }) {
  const [leaving, setLeaving] = useState<'sign_out' | 'delete' | null>(null)
  const { account, recoveryKeySaved } = state
  // The server does not know this computer any more, so only signing out is left.
  const out = state.phase.kind === 'on' && state.phase.status.kind === 'signed_out'
  if (!account) return null
  return (
    <SettingsCard title="Account">
      <Row
        label={
          account.signIn !== 'password' ? (
            `Signed in with ${account.signIn}`
          ) : account.accountName ? (
            <>
              Signed in as <Name>{account.accountName}</Name>
            </>
          ) : (
            'Signed in'
          )
        }
        action={
          <Button size="sm" variant="secondary" onClick={() => setLeaving('sign_out')}>
            Sign out
          </Button>
        }
      >
        <Name>{account.serverName}</Name> · {megabytes(account.usedBytes)} of{' '}
        {megabytes(account.maxBytes)} MB
      </Row>
      <Row
        label="Recovery key"
        action={
          <Button
            size="sm"
            variant="secondary"
            aria-label="Show recovery key"
            onClick={() => openSyncDialog({ kind: 'recovery_key', first: false })}
          >
            Show…
          </Button>
        }
      >
        Gets you back in when no other computer is at hand. The server cannot do that for you.
        {!recoveryKeySaved && (
          <strong className="block font-semibold text-foreground">
            You have not saved it yet.
          </strong>
        )}
      </Row>
      <BackupRow label="Backup file">A copy of everything that syncs, in one file.</BackupRow>
      {!out && (
        <>
          <Row
            label="New key"
            action={
              <Button
                size="sm"
                variant="secondary"
                onClick={() => openSyncDialog({ kind: 'start_new' })}
              >
                Start with a new key…
              </Button>
            }
          >
            For the case that somebody else may have the key, for example after a theft.
          </Row>
          <Row
            label="Delete account"
            action={
              <Button
                size="sm"
                variant="secondary"
                aria-label="Delete account"
                onClick={() => setLeaving('delete')}
              >
                Delete…
              </Button>
            }
          >
            Removes everything from the server. Your computers keep their copies.
          </Row>
        </>
      )}
      {leaving === 'sign_out' && (
        <SignOutDialog unsynced={state.unsynced} onClose={() => setLeaving(null)} />
      )}
      {leaving === 'delete' && (
        <DeleteAccountDialog state={state} onClose={() => setLeaving(null)} />
      )}
    </SettingsCard>
  )
}
