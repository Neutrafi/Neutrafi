import { useEffect, useId, useState, type ReactNode } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Name, Problem, Text, useAction, WaitButton } from '@/components/sync/SyncParts'
import { openSyncDialog } from '@/components/sync/syncUi'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { formatAge } from '@/lib/survey/storage'
import { computerWord, holdingText, kindName, listNames } from '@/lib/sync'
import {
  backupSave,
  syncDeleteAccount,
  syncDeleted,
  syncRestoreDeleted,
  syncSetKinds,
  syncSignOut,
  syncSignOutComputer,
  type DeletedItem,
  type FailedItem,
  type SyncComputer,
  type SyncState,
} from '@/lib/syncApi'

/** A question with Cancel and one thing to do. It closes when that is done. */
function Confirm({
  title,
  label,
  busyLabel,
  danger,
  testId,
  work,
  onClose,
  children,
}: {
  title: string
  label: string
  busyLabel: string
  danger?: boolean
  testId: string
  work: () => Promise<unknown>
  onClose: () => void
  children: ReactNode
}) {
  const { busy, error, run } = useAction()
  const go = async () => {
    if (await run(work)) onClose()
  }
  return (
    <AccessibleDialog
      title={title}
      onClose={onClose}
      closeOnOutsideClick={false}
      testId={testId}
      widthClass="max-w-[480px]"
      footer={
        <>
          <Button variant="secondary" data-autofocus onClick={onClose}>
            Cancel
          </Button>
          <WaitButton
            variant={danger ? 'destructive' : 'default'}
            waiting={busy}
            onClick={() => void go()}
          >
            {busy ? busyLabel : label}
          </WaitButton>
        </>
      }
    >
      <div className="flex flex-col gap-3">{children}</div>
      <Problem>{error}</Problem>
    </AccessibleDialog>
  )
}

export function SignOutDialog({ state, onClose }: { state: SyncState; onClose: () => void }) {
  const { phase, unsynced } = state
  const word = computerWord(useHostPermissions()?.platform)
  const away = phase.kind === 'on' && ['offline', 'server_unreachable'].includes(phase.status.kind)
  // The key goes with the sign-out. One that the account does not use any more opens nothing.
  const losesKey =
    !state.recoveryKeySaved && phase.kind === 'on' && phase.status.kind !== 'key_changed'
  // Only a computer that has synced has a name here, so it had the key.
  const others = state.computers.flatMap((other) => (!other.this && other.name ? [other.name] : []))
  const showKey = () => {
    onClose()
    openSyncDialog({ kind: 'recovery_key', first: false })
  }
  return (
    <Confirm
      title="Sign out on this computer?"
      label="Sign out"
      busyLabel="Signing out…"
      testId="sync-sign-out"
      work={syncSignOut}
      onClose={onClose}
    >
      <Text>
        Everything stays on this computer{losesKey ? '' : ' and in your account'}. Changes you make
        here no longer reach your other computers.
      </Text>
      {losesKey && (
        <>
          <p className="nf-note text-foreground" data-tone="warning">
            <span className="min-w-0">
              You have not saved the recovery key, and signing out removes the key from this {word}.{' '}
              {others.length === 0 ? (
                `No other computer that syncs can let this ${word} in again, so nobody could open your account after that.`
              ) : (
                <>
                  <Name>{listNames(others)}</Name> can let this {word} in again, as long as{' '}
                  {others.length === 1 ? 'it is' : 'one of them is'} still signed in.
                </>
              )}
            </span>
          </p>
          <Button size="sm" variant="secondary" className="self-start" onClick={showKey}>
            Show or save the key…
          </Button>
        </>
      )}
      {unsynced > 0 && (
        <p className="nf-note text-foreground" data-tone="warning">
          {unsynced === 1
            ? '1 change has not been synced yet. It stays here.'
            : `${unsynced} changes have not been synced yet. They stay here.`}
        </p>
      )}
      {away && (
        <Text>
          The server cannot hear of it now and keeps this {word} in its list. Sign it out there from
          another computer.
        </Text>
      )}
    </Confirm>
  )
}

export function SignOutComputerDialog({
  computer,
  onClose,
}: {
  computer: SyncComputer
  onClose: () => void
}) {
  const name = computer.name ?? 'the new computer'
  return (
    <Confirm
      title={`Sign out ${name}?`}
      label="Sign it out"
      busyLabel="Signing out…"
      testId="sync-sign-out-computer"
      work={() => syncSignOutComputer(computer.id)}
      onClose={onClose}
    >
      <Text>
        It stops syncing at once and keeps the profiles and settings it already has. Use this for a
        computer you lost or gave away.
      </Text>
    </Confirm>
  )
}

export function AppSettingsDialog({
  yourSound,
  onClose,
}: {
  yourSound: boolean
  onClose: () => void
}) {
  const word = computerWord(useHostPermissions()?.platform)
  return (
    <Confirm
      title="Use the app settings of your account?"
      label="Use them"
      busyLabel="Turning on…"
      testId="sync-app-settings"
      work={() => syncSetKinds(yourSound, true)}
      onClose={onClose}
    >
      <Text>
        They replace appearance, reminders and volume display on this {word}. Shortcuts, app lists
        and ducking change only if they come from a computer with the same system.
      </Text>
      <Text>After that, a change here goes to your other computers too.</Text>
    </Confirm>
  )
}

export function DeleteAccountDialog({ state, onClose }: { state: SyncState; onClose: () => void }) {
  const [backup, setBackup] = useState(true)
  const id = useId()
  const names = state.computers.flatMap(({ name }) => (name ? [name] : []))
  const work = async () => {
    // Nothing is deleted before the file is there. The account can have a good
    // copy of a file that is damaged here.
    const saved = backup ? await backupSave() : undefined
    if (saved === null) throw new Error('No backup file was saved, so the account was not deleted.')
    if (saved && saved.missing.length > 0)
      throw new Error(`${saved.missing.join(' ')} The account was not deleted.`)
    await syncDeleteAccount()
  }
  return (
    <Confirm
      title="Delete your sync account?"
      label="Delete account"
      busyLabel="Deleting…"
      danger
      testId="sync-delete-account"
      work={work}
      onClose={onClose}
    >
      <Text>
        The server deletes everything it holds for you, at once: {holdingText(state.here)}, your
        settings and your sign-in.
      </Text>
      <Text strong>
        <Name>{names.length > 0 ? listNames(names) : 'Your computers'}</Name>{' '}
        {names.length === 1 ? 'keeps its copy and stops' : 'keep their copies and stop'} syncing.
        You cannot undo this.
      </Text>
      <div className="flex items-center gap-3">
        <Checkbox
          id={id}
          checked={backup}
          onCheckedChange={(checked) => setBackup(checked === true)}
        />
        <label htmlFor={id} className="text-[13px] font-medium">
          Save a backup file first
        </label>
      </div>
    </Confirm>
  )
}

export function FailedDialog({ failed, onClose }: { failed: FailedItem[]; onClose: () => void }) {
  return (
    <AccessibleDialog
      title="These could not sync"
      description="They stay on this computer. Everything else is up to date."
      onClose={onClose}
      testId="sync-failed"
      footer={
        <Button data-autofocus onClick={onClose}>
          Done
        </Button>
      }
    >
      <ItemList>
        {failed.map(({ kind, name, reason }) => (
          <Item key={`${kind} ${name}`} name={name}>
            {kindName(kind)} · {reason}
          </Item>
        ))}
      </ItemList>
    </AccessibleDialog>
  )
}

export function DeletedDialog({ onClose }: { onClose: () => void }) {
  const [items, setItems] = useState<DeletedItem[] | null>(null)
  const [said, setSaid] = useState('')
  const load = useAction()
  const restore = useAction()
  const { run } = load
  useEffect(() => {
    void run(async () => setItems(await syncDeleted()))
    // One read when it opens; the button below repeats it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  const bringBack = (item: DeletedItem) =>
    restore.run(async () => {
      await syncRestoreDeleted(item.id)
      setItems((before) => before?.filter(({ id }) => id !== item.id) ?? null)
      setSaid(`${item.name} is back on your computers.`)
    })
  return (
    <AccessibleDialog
      title="Recently deleted"
      description="Kept for 30 days on the server."
      onClose={onClose}
      testId="sync-deleted"
      widthClass="max-w-[560px]"
      footer={
        <Button data-autofocus onClick={onClose}>
          Done
        </Button>
      }
    >
      {load.error ? (
        <>
          <Problem>{load.error}</Problem>
          <WaitButton
            size="sm"
            variant="secondary"
            className="mt-3"
            waiting={load.busy}
            onClick={() => void run(async () => setItems(await syncDeleted()))}
          >
            Try again
          </WaitButton>
        </>
      ) : items === null ? (
        <Text>Asking the server…</Text>
      ) : items.length === 0 ? (
        <Text>Nothing was deleted in the last 30 days.</Text>
      ) : (
        <ItemList>
          {items.map((item) => (
            <Item
              key={item.id}
              name={item.name}
              action={
                <WaitButton
                  size="sm"
                  variant="secondary"
                  aria-label={`Restore ${item.name}`}
                  waiting={restore.busy}
                  onClick={() => void bringBack(item)}
                >
                  Restore
                </WaitButton>
              }
            >
              {kindName(item.kind)} · deleted on <Name>{item.deletedBy}</Name>,{' '}
              {formatAge(item.deletedAtMs)}
            </Item>
          ))}
        </ItemList>
      )}
      <Problem>{restore.error}</Problem>
      <p role="status" className="mt-2 break-words text-[12px]">
        {said}
      </p>
    </AccessibleDialog>
  )
}

const ItemList = ({ children }: { children: ReactNode }) => (
  <ul className="nf-tile !rounded-[14px] px-4">{children}</ul>
)

function Item({
  name,
  action,
  children,
}: {
  name: string
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-[var(--nf-color-border-subtle)] py-3 first:border-t-0">
      <div className="min-w-0 flex-1 basis-40">
        <p className="break-words text-[13px] font-semibold">
          <Name>{name}</Name>
        </p>
        <p className="break-words text-[11.5px] leading-4 text-[var(--nf-color-text-secondary)]">
          {children}
        </p>
      </div>
      {action}
    </li>
  )
}
