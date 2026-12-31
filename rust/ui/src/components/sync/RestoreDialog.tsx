import { useId, useState } from 'react'
import { Check } from 'lucide-react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  backupProblem,
  holdingLines,
  holdingText,
  isEmpty,
  listNames,
  outputsText,
} from '@/lib/sync'
import {
  backupRestore,
  syncOutputOffers,
  type BackupPreview,
  type OutputOffer,
  type Restored,
} from '@/lib/syncApi'
import { soundCameAlong } from '@/onboarding/onboardingStore'
import { Name, Problem, Text, useAction, WaitButton } from './SyncParts'
import { closeSyncDialog, openBackup, openSyncDialog } from './syncUi'

/** The file could not be opened. */
export function RestoreProblemDialog({ problem }: { problem: string }) {
  const choose = useAction()
  return (
    <AccessibleDialog
      title="Restore from a backup file"
      onClose={closeSyncDialog}
      closeOnOutsideClick={false}
      testId="sync-restore"
      footer={
        <>
          <Button variant="secondary" onClick={closeSyncDialog}>
            Cancel
          </Button>
          <WaitButton
            data-autofocus
            waiting={choose.busy}
            onClick={() => void choose.run(() => openBackup())}
          >
            Choose another file…
          </WaitButton>
        </>
      }
    >
      <Problem>{problem}</Problem>
    </AccessibleDialog>
  )
}

/** What is in the backup file, and which part of it to bring in. */
export function RestoreDialog({ preview }: { preview: BackupPreview }) {
  const [sound, setSound] = useState(true)
  const [settings, setSettings] = useState(preview.appSettings)
  const [result, setResult] = useState<{ restored: Restored; offers: OutputOffer[] } | null>(null)
  const restore = useAction(backupProblem)
  const id = useId()
  const go = () =>
    void restore.run(async () => {
      const restored = await backupRestore(sound, settings)
      soundCameAlong(restored)
      // Without this list the person still finds the sounds in Outputs.
      const offers = sound ? await syncOutputOffers().catch(() => []) : []
      setResult({ restored, offers })
    })
  if (result) return <RestoredDialog {...result} settings={settings} />

  const parts = [
    {
      label: 'Your sound',
      text: `${holdingText(preview.sound)}, ${outputsText(preview.sound.outputs)}`,
      checked: sound,
      set: setSound,
      there: true,
    },
    {
      label: 'App settings',
      text: !preview.appSettings
        ? 'This file has none.'
        : preview.otherSystem
          ? 'They replace appearance, reminders and volume display here. Shortcuts, app lists and ducking stay: the file comes from another system.'
          : 'They replace appearance, reminders, volume display, shortcuts, app lists and ducking here.',
      checked: settings,
      set: setSettings,
      there: preview.appSettings,
    },
  ]
  return (
    <AccessibleDialog
      title="Restore from a backup file"
      description={
        <>
          <Name>{preview.fileName}</Name> · saved on <Name>{preview.computer}</Name>,{' '}
          {new Date(preview.createdAtMs).toLocaleDateString()}
        </>
      }
      onClose={closeSyncDialog}
      closeOnOutsideClick={false}
      testId="sync-restore"
      widthClass="max-w-[540px]"
      footer={
        <>
          <Button variant="secondary" onClick={closeSyncDialog}>
            Cancel
          </Button>
          <WaitButton
            data-autofocus
            waiting={restore.busy}
            disabled={!sound && !settings}
            onClick={go}
          >
            {restore.busy ? 'Restoring…' : 'Restore'}
          </WaitButton>
        </>
      }
    >
      <ul className="flex flex-col gap-3">
        {parts.map((part, index) => (
          <li key={part.label} className="flex items-start gap-3">
            <Checkbox
              id={`${id}-${index}`}
              className="mt-[3px]"
              checked={part.checked}
              disabled={!part.there || restore.busy}
              aria-describedby={`${id}-${index}-text`}
              onCheckedChange={(checked) => part.set(checked === true)}
            />
            <div className="min-w-0">
              <label htmlFor={`${id}-${index}`} className="text-[13px] font-semibold">
                {part.label}
              </label>
              <p
                id={`${id}-${index}-text`}
                className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]"
              >
                {part.text}
              </p>
            </div>
          </li>
        ))}
      </ul>
      <p className="nf-note my-4 text-foreground" data-tone="live">
        <Check aria-hidden="true" />
        <span className="min-w-0">
          No sound here is replaced. A profile with the same name but other content comes in under a
          new name, “Studio room (from <Name>{preview.computer}</Name>)”.
        </span>
      </p>
      <Text>Before it starts, Neutrafi saves a backup of this computer, so you can go back.</Text>
      <Problem>{restore.error}</Problem>
    </AccessibleDialog>
  )
}

function RestoredDialog({
  restored,
  offers,
  settings,
}: {
  restored: Restored
  offers: OutputOffer[]
  settings: boolean
}) {
  const { problems } = restored
  const sound = isEmpty(restored)
    ? problems.length > 0
      ? 'No new sound came in.'
      : 'The sound in the file was here already.'
    : `${listNames(holdingLines(restored).filter((line) => !line.startsWith('0 ')))} came in.`
  return (
    <AccessibleDialog
      title={problems.length > 0 ? 'Restored, but not everything' : 'Restored'}
      description={settings ? `${sound} The app settings came in.` : sound}
      onClose={closeSyncDialog}
      closeOnOutsideClick={false}
      testId="sync-restored"
      widthClass="max-w-[460px]"
      footer={
        <>
          <Button
            variant={offers.length > 0 ? 'secondary' : 'default'}
            data-autofocus
            onClick={closeSyncDialog}
          >
            Done
          </Button>
          {offers.length > 0 && (
            <Button onClick={() => openSyncDialog({ kind: 'outputs', offers })}>
              Choose for outputs…
            </Button>
          )}
        </>
      }
    >
      <Text>
        {offers.length > 0
          ? 'The file also has the sound of your outputs. Choose where to use it.'
          : 'Choose a profile in the menu at the top. Your EQs are in EQ.'}
      </Text>
      <Problem>{problems.join(' ')}</Problem>
    </AccessibleDialog>
  )
}
