import { useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { headphoneName, OnlineCredits } from '@/components/OnlineCredits'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import type { OnlineCorrection, OnlineHit, OnlineSource } from '@/lib/eqOnlineApi'
import { correctionFrequencyRange, correctionKindLabel } from '@/lib/headphone'
import { headphoneProfileId } from '@/lib/profiles'
import { messageOf } from '@/lib/utils'
import type { HeadphoneActions } from '@/pages/calibrate/CalibrateOverview'
import { CorrectionCurve, PanelFooter, PanelTitle, UseButton } from './CorrectionPanel'
import { PROFILES_CHANGED, useIsSaved } from './useHeadphoneProfiles'
import type { HeadphoneCorrection, HeadphoneKind, ProfileSummary } from '@/types'

export interface OnlineChoice {
  kind: 'online'
  hit: OnlineHit
  /** Null while they are read. */
  items: OnlineCorrection[] | null
  index: number
  error: string | null
}

export interface FileChoice {
  kind: 'file'
  text: string
  /** Empty for pasted text. */
  fileName: string
  modelName: string
  headphoneKind: HeadphoneKind
  correction: HeadphoneCorrection | null
  measured: boolean
  error: { message: string; line?: number } | null
}

interface PanelActions extends HeadphoneActions {
  saved: ProfileSummary[] | null
  outputName: string
}

/** A short name for one correction: its author, and who measured where that differs. */
function shortName({ author, details }: OnlineCorrection): string {
  const measured = /^Measured by (.+)$/.exec(details)?.[1]
  return measured ? `${author} · ${measured}` : author
}

/** Adds the details only where a segment further left already has the short name. */
function segmentName(item: OnlineCorrection, shown: OnlineCorrection[]): string {
  const name = shortName(item)
  return shown.slice(0, shown.indexOf(item)).some((other) => shortName(other) === name)
    ? `${name} · ${item.details}`
    : name
}

function SourceChooser({
  name,
  items,
  index,
  onIndex,
}: {
  name: string
  items: OnlineCorrection[]
  index: number
  onIndex: (index: number) => void
}) {
  const [all, setAll] = useState(false)
  // The first two, and the chosen one where it is another.
  const shown = items.filter((_, place) => place < 2 || place === index)
  const rest = items.length - shown.length
  return (
    <div className="mt-3 flex">
      <div className="nf-segmented max-w-full" role="group" aria-label="Correction">
        {shown.map((item) => (
          <button
            key={item.id}
            type="button"
            className="nf-segment flex min-h-7 min-w-0 items-center !text-[12px]"
            title={`${item.author} · ${item.details}`}
            aria-pressed={items[index] === item}
            onClick={() => onIndex(items.indexOf(item))}
          >
            <span className="truncate">{segmentName(item, shown)}</span>
            {item === items[0] && (
              <span className="ml-1.5 shrink-0 text-[10.5px] font-medium text-[var(--nf-color-text-secondary)]">
                Suggested
              </span>
            )}
          </button>
        ))}
        {rest > 0 && (
          <button
            type="button"
            className="nf-segment min-h-7 shrink-0 !text-[12px]"
            aria-haspopup="dialog"
            onClick={() => setAll(true)}
          >
            {rest} more…
          </button>
        )}
      </div>
      {all && (
        <AccessibleDialog
          title={`Corrections for ${name}`}
          onClose={() => setAll(false)}
          footer={
            <Button variant="secondary" onClick={() => setAll(false)}>
              Cancel
            </Button>
          }
        >
          <ul className="max-h-[50vh] overflow-y-auto">
            {items.map((item, place) => (
              <li key={item.id}>
                <button
                  type="button"
                  aria-pressed={place === index}
                  onClick={() => {
                    onIndex(place)
                    setAll(false)
                  }}
                  className="flex w-full flex-col rounded-control px-3 py-2 text-left hover:bg-[var(--nf-ink-tint)] aria-pressed:bg-[var(--nf-ink-tint)]"
                >
                  <span className="text-[13px] font-semibold">
                    {item.author}
                    {place === 0 && (
                      <span className="ml-2 text-[11px] font-medium text-[var(--nf-color-text-secondary)]">
                        Suggested
                      </span>
                    )}
                  </span>
                  <span className="text-[12px] text-[var(--nf-color-text-secondary)]">
                    {item.details}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </AccessibleDialog>
      )}
    </div>
  )
}

export function ChosenOnline({
  choice,
  source,
  onIndex,
  saved,
  outputName,
  onSaveProfile,
  onActivate,
  activeProfileId,
}: PanelActions & {
  choice: OnlineChoice
  source: OnlineSource
  onIndex: (index: number) => void
}) {
  const [linkError, setLinkError] = useState<string | null>(null)
  const { hit, items, index } = choice
  const name = headphoneName(hit)
  const item = items?.[index]
  const count = items?.length ?? hit.corrections

  if (!item) {
    return (
      <>
        <PanelTitle>{name}</PanelTitle>
        {choice.error ? (
          <p role="alert" className="mt-2 text-[13px] text-[var(--nf-color-feedback-danger)]">
            {choice.error}
          </p>
        ) : (
          <p role="status" className="mt-2 text-[13px] text-[var(--nf-color-text-secondary)]">
            {items ? 'No correction for this headphone can be used.' : 'Reading the corrections…'}
          </p>
        )}
      </>
    )
  }

  const credit = {
    author: item.author,
    details: item.details,
    link: item.link,
    sourceName: source.name,
    sourceUrl: source.homepage,
    licenceName: source.licenceName,
    licenceUrl: source.licenceUrl,
  }
  const { correction } = item
  const id = headphoneProfileId(correction)
  const profileName = `Headphones · ${correction.modelName}`

  return (
    <>
      <PanelTitle>{name}</PanelTitle>
      <p className="text-[13px] text-[var(--nf-color-text-secondary)]">
        {count} {count === 1 ? 'correction' : 'corrections'}.
        {index === 0 && count > 1 && ' This one is suggested first.'}
      </p>
      {items && items.length > 1 && (
        <SourceChooser name={name} items={items} index={index} onIndex={onIndex} />
      )}
      <CorrectionCurve
        correction={correction}
        facts={[
          item.details,
          `${correction.bands.length} ${correction.bands.length === 1 ? 'filter' : 'filters'}`,
        ]}
      />
      {linkError && (
        <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
          {linkError}
        </p>
      )}
      <PanelFooter
        credits={
          <OnlineCredits
            credit={credit}
            correctionId={item.id}
            onError={(e) => setLinkError(messageOf(e))}
          />
        }
      >
        <UseButton
          key={id}
          profileId={id}
          name={profileName}
          outputName={outputName}
          activeProfileId={activeProfileId}
          onActivate={onActivate}
          // Saving again would take back a name the person gave it.
          save={
            saved?.some((profile) => profile.id === id)
              ? null
              : async () => {
                  await onSaveProfile(correction, credit)
                  window.dispatchEvent(new Event(PROFILES_CHANGED))
                }
          }
        />
      </PanelFooter>
    </>
  )
}

const KINDS: ReadonlyArray<{ id: HeadphoneKind; label: string }> = [
  { id: 'overEar', label: 'Over-ear' },
  { id: 'inEar', label: 'In-ear' },
]

export function ChosenFile({
  choice,
  onName,
  onHeadphoneKind,
  saved,
  outputName,
  onSaveProfile,
  onActivate,
  activeProfileId,
}: PanelActions & {
  choice: FileChoice
  onName: (modelName: string) => void
  onHeadphoneKind: (kind: HeadphoneKind) => void
}) {
  const { correction, error, fileName } = choice
  const id = correction && headphoneProfileId(correction)
  const isSaved = useIsSaved(id, correction, saved)

  if (!correction || !id) {
    return (
      <>
        <PanelTitle>{fileName || 'Pasted text'}</PanelTitle>
        <div
          role="alert"
          aria-label="Import errors"
          data-testid="import-errors"
          data-tone="danger"
          className="nf-notice mt-3 p-3.5"
        >
          <p className="text-[12px] font-semibold text-[var(--nf-color-feedback-danger)]">
            Could not import this file
          </p>
          <p className="mt-1.5 font-mono text-[11px] leading-4">
            {error?.line !== undefined ? `Line ${error.line}: ` : ''}
            {error?.message}
          </p>
        </div>
      </>
    )
  }

  const modelName = choice.modelName.trim() || correction.modelName
  const profileName = `Headphones · ${modelName}`
  const kept =
    isSaved && saved?.some((profile) => profile.id === id && profile.name === profileName)

  return (
    <div className="flex min-h-0 flex-1 flex-col" data-testid="import-preview">
      <label
        htmlFor="headphone-model"
        className="text-[11.5px] font-medium text-[var(--nf-color-text-secondary)]"
      >
        Model name
      </label>
      <Input
        id="headphone-model"
        className="mt-1 !text-[16px] font-semibold"
        value={choice.modelName}
        onChange={(event) => onName(event.target.value)}
      />
      <p className="mt-1.5 text-[13px] text-[var(--nf-color-text-secondary)]">1 correction.</p>
      {choice.measured && (
        <div className="mt-2 flex flex-wrap items-center gap-3">
          <p id="headphone-kind" className="text-[13px] font-medium">
            Over-ear or in-ear?
          </p>
          <div className="nf-segmented" role="group" aria-labelledby="headphone-kind">
            {KINDS.map((kind) => (
              <button
                key={kind.id}
                type="button"
                className="nf-segment min-h-7 !text-[12px]"
                aria-pressed={choice.headphoneKind === kind.id}
                onClick={() => onHeadphoneKind(kind.id)}
              >
                {kind.label}
              </button>
            ))}
          </div>
        </div>
      )}
      <CorrectionCurve
        correction={correction}
        label="Imported headphone correction"
        facts={[
          fileName || 'Pasted text',
          correctionKindLabel(correction),
          correctionFrequencyRange(correction),
        ]}
      />
      <PanelFooter>
        <UseButton
          key={`${id}-${choice.modelName}`}
          profileId={id}
          name={profileName}
          outputName={outputName}
          activeProfileId={isSaved ? activeProfileId : null}
          onActivate={onActivate}
          save={
            kept
              ? null
              : async () => {
                  await onSaveProfile({
                    ...correction,
                    modelName,
                    source: fileName || 'pasted text',
                  })
                  window.dispatchEvent(new Event(PROFILES_CHANGED))
                }
          }
        />
      </PanelFooter>
    </div>
  )
}
