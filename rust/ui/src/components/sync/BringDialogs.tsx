import { useState } from 'react'
import { Check } from 'lucide-react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { radioKeys } from '@/lib/radioKeys'
import { computerWord, holdingLines, isEmpty } from '@/lib/sync'
import {
  syncCloseNotice,
  syncFirstContact,
  syncOutputOffers,
  syncSignOut,
  syncState,
  syncTakeOutputSounds,
  type Holding,
  type OutputOffer,
  type SyncPhase,
  type SyncState,
} from '@/lib/syncApi'
import { soundCameAlong } from '@/onboarding/onboardingStore'
import { Name, Problem, Text, useAction, WaitButton } from './SyncParts'
import { closeSyncDialog, holdStep, openSyncDialog, putOffStep } from './syncUi'

function Side({ title, holding }: { title: string; holding: Holding }) {
  return (
    <div className="nf-tile min-w-0 flex-1 basis-48 !rounded-[14px] p-4">
      <p className="text-[13px] font-semibold">{title}</p>
      {isEmpty(holding) ? (
        <Text>Nothing yet</Text>
      ) : (
        <ul className="mt-1.5 text-[12.5px] leading-[21px] text-[var(--nf-color-text-secondary)]">
          {holdingLines(holding).map((line) => (
            <li key={line}>{line.replace(/^0 /, 'No ')}</li>
          ))}
        </ul>
      )}
    </div>
  )
}

type Preview = Extract<SyncPhase, { kind: 'first_contact' }>['preview']

/**
 * What of the account is here after the first sync, and the whole of it while the
 * server stopped answering before the rest came.
 */
function cameAlong({ account, here }: Preview, now: SyncState): [Holding, Holding | null] {
  const status = now.phase.kind === 'on' ? now.phase.status.kind : ''
  const away = ['offline', 'server_unreachable', 'syncing'].includes(status)
  const more = (kind: keyof Holding) =>
    Math.max(0, Math.min(account[kind], now.here[kind] - here[kind]))
  const came = {
    profiles: more('profiles'),
    eqs: more('eqs'),
    microphones: more('microphones'),
  }
  const all = (Object.keys(came) as (keyof Holding)[]).every((kind) => came[kind] === account[kind])
  return away && !all ? [came, account] : [account, null]
}

/** The account and this computer meet for the first time. Both keep what they have. */
export function BringDialog({ phase }: { phase: Extract<SyncPhase, { kind: 'first_contact' }> }) {
  const word = computerWord(useHostPermissions()?.platform)
  const [take, setTake] = useState(false)
  const start = useAction()
  const cancel = useAction()
  const busy = start.busy || cancel.busy
  const { account, here, settingsFrom } = phase.preview

  const go = async () => {
    // Sync is on as soon as this is sent; the page stays until the outputs are known.
    holdStep(phase)
    await start.run(async () => {
      await syncFirstContact(take)
      soundCameAlong(...cameAlong(phase.preview, await syncState()))
      // Without this list the person still finds the sounds in Outputs.
      const offers = await syncOutputOffers().catch(() => [])
      if (offers.length > 0) openSyncDialog({ kind: 'outputs', offers })
    })
    holdStep(null)
  }

  const choices = [
    {
      take: false,
      label: `Keep the settings of this ${word}`,
      hint: 'They do not sync here. You can turn that on later.',
    },
    {
      take: true,
      label: (
        <>
          Use the settings from <Name>{settingsFrom}</Name>
        </>
      ),
      hint: null,
    },
  ]
  return (
    <AccessibleDialog
      title={`Bring your sound to this ${word}`}
      onClose={() => putOffStep('first_contact')}
      closeLabel="Close and go on later"
      closeOnOutsideClick={false}
      testId="sync-bring"
      widthClass="max-w-[560px]"
      footer={
        <>
          <WaitButton
            variant="secondary"
            waiting={busy}
            onClick={() => void cancel.run(syncSignOut)}
          >
            Cancel and sign out
          </WaitButton>
          <WaitButton waiting={busy} onClick={() => void go()}>
            {start.busy ? 'Starting…' : 'Start sync'}
          </WaitButton>
        </>
      }
    >
      <div className="flex flex-wrap gap-3">
        <Side title="In your account" holding={account} />
        <Side title={`On this ${word}`} holding={here} />
      </div>
      <p className="nf-note mt-3 text-foreground" data-tone="live">
        <Check aria-hidden="true" />
        Both are kept. No sound on this {word} is replaced or deleted.
      </p>
      {settingsFrom !== null && (
        <>
          <h3 id="sync-settings-choice" className="mt-4 text-[13px] font-semibold">
            App settings
          </h3>
          <div
            role="radiogroup"
            aria-labelledby="sync-settings-choice"
            className="mt-2 flex flex-col gap-2"
          >
            {choices.map((choice, index) => (
              <button
                key={String(choice.take)}
                type="button"
                role="radio"
                aria-checked={take === choice.take}
                tabIndex={take === choice.take ? 0 : -1}
                onKeyDown={radioKeys(choices.length, index, (next) => setTake(choices[next].take))}
                onClick={() => setTake(choice.take)}
                className="nf-tile flex items-start gap-3 !rounded-[14px] px-3.5 py-3 text-left"
              >
                <span
                  className="nf-radio mt-0.5"
                  data-checked={take === choice.take}
                  aria-hidden="true"
                />
                <span className="min-w-0">
                  <span className="block text-[13px] font-medium">{choice.label}</span>
                  {choice.hint && (
                    <span className="mt-0.5 block text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                      {choice.hint}
                    </span>
                  )}
                </span>
              </button>
            ))}
          </div>
        </>
      )}
      <Problem>{start.error ?? cancel.error}</Problem>
    </AccessibleDialog>
  )
}

const LEAVE = ''

/** Sounds from other computers for the outputs here. Only the same name is preselected. */
export function OutputsDialog({
  offers,
  noticeId,
}: {
  offers: OutputOffer[]
  noticeId?: string | undefined
}) {
  const word = computerWord(useHostPermissions()?.platform)
  const [picks, setPicks] = useState<Record<string, string>>(() =>
    Object.fromEntries(
      offers.map((output) => [
        output.outputId,
        output.offers.find((offer) => offer.sameName)?.id ?? LEAVE,
      ]),
    ),
  )
  const use = useAction()
  const take = Object.entries(picks)
    .filter(([, offerId]) => offerId !== LEAVE)
    .map(([outputId, offerId]) => ({ outputId, offerId }))
  const go = async () => {
    const done = await use.run(async () => {
      if (take.length > 0) await syncTakeOutputSounds(take)
      if (noticeId) await syncCloseNotice(noticeId)
    })
    if (done) closeSyncDialog()
  }
  return (
    <AccessibleDialog
      title="Which sound for which output?"
      description="Each output has its own correction, target and EQ. Take over the ones you set up on another computer."
      onClose={closeSyncDialog}
      closeLabel="Not now"
      closeOnOutsideClick={false}
      testId="sync-outputs"
      widthClass="max-w-[620px]"
      footer={
        <>
          <Button variant="secondary" onClick={closeSyncDialog}>
            Not now
          </Button>
          <WaitButton
            data-autofocus
            waiting={use.busy}
            disabled={take.length === 0}
            onClick={() => void go()}
          >
            Use these
          </WaitButton>
        </>
      }
    >
      <ul className="nf-tile !rounded-[14px] px-4">
        {offers.map((output) => {
          const same = output.offers.find((offer) => offer.sameName)
          return (
            <li
              key={output.outputId}
              className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-[var(--nf-color-border-subtle)] py-3 first:border-t-0"
            >
              <div className="min-w-0 flex-1 basis-40">
                <p className="break-words text-[13px] font-semibold">
                  <Name>{output.outputName}</Name>
                </p>
                <Text>
                  {same ? (
                    <>
                      Same name on <Name>{same.computer}</Name>
                    </>
                  ) : (
                    `Only on this ${word}`
                  )}
                </Text>
              </div>
              <select
                aria-label={`Sound for ${output.outputName}`}
                className="nf-select min-w-0 max-w-full flex-1 basis-56"
                value={picks[output.outputId]}
                onChange={(event) =>
                  setPicks((before) => ({ ...before, [output.outputId]: event.target.value }))
                }
              >
                <option value={LEAVE}>Leave as it is</option>
                {output.offers.map((offer) => (
                  <option key={offer.id} value={offer.id}>
                    {`Sound of ${offer.outputName} on ${offer.computer}`}
                  </option>
                ))}
              </select>
            </li>
          )
        })}
      </ul>
      <div className="mt-3">
        <Text>The volume stays where it is. “Copy from…” in Outputs does the same later.</Text>
      </div>
      <Problem>{use.error}</Problem>
    </AccessibleDialog>
  )
}
