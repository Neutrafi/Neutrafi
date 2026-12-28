import { useId, useMemo, useState, type ReactNode } from 'react'
import { Check, Pencil, Plus } from 'lucide-react'
import { LegendItem, ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Slider } from '@/components/ui/slider'
import { Switch } from '@/components/ui/switch'
import type { RoomCurveInfo } from '@/lib/roomApi'
import {
  FINE_TUNE_RANGE_DB,
  FINE_TUNE_STEP_DB,
  addOnActive,
  buildRoomTarget,
  isPersonalised,
  isRoomPreset,
  predictTowardTarget,
  roomAddOns,
  roomCardGroups,
  roomPresetName,
  withAddOn,
  withFineTune,
  withRoomPreset,
  comparePreset,
  NO_COMPARE,
  type SavedRoomTarget,
} from '@/lib/roomTargets'
import type { ResponsePoint, RoomTarget } from '@/types'
import { SavedTargetList, SaveTargetAs } from './SavedTargets'
import { TARGET_COLUMNS, TARGET_LIST, TARGET_LIST_BOX, TargetGroup, TargetRow } from './TargetRow'
import { useRoomCardCurves, useRoomTargetCurve } from './useRoomTargetCatalog'

export interface TargetLibraryProps {
  catalog: RoomCurveInfo[] | null
  catalogError?: string | null
  target: RoomTarget
  onTarget: (target: RoomTarget) => void
  measured?: ResponsePoint[]
  /** The designer's prediction; absent, the graph estimates it from `measured`. */
  predicted?: ResponsePoint[]
  savedTargets?: SavedRoomTarget[]
  /** Save the current target by name; absent hides "Save as…". Rejects with a message to show. */
  onSaveAs?: (name: string) => Promise<void>
  /** Delete a saved target; absent hides "Delete…". Rejects with a message to show. */
  onDeleteSaved?: (name: string) => Promise<void>
  /** Open the Custom target editor; absent disables the button. */
  onCustom?: () => void
  /** "Compare with", when the caller keeps it (the survey carries it to Listen). */
  compareChoice?: string
  onCompareChoice?: (choice: string) => void
  /** The target the correction is designed to now; the list marks it. */
  applied?: RoomTarget
  /**
   * The page's own title line, with the name of the target and "Compare with"
   * in it. Absent, both stand above the graph.
   */
  header?: (title: string, compare: ReactNode) => ReactNode
  /** What stands under the sliders, such as the Apply bar. */
  footer?: ReactNode
}

function formatDb(value: number): string {
  const sign = value > 0 ? '+' : value < 0 ? '−' : ''
  return `${sign}${Math.abs(value).toFixed(1)} dB`
}

/** The targets as a list, a graph with up to two comparisons, fine-tune, add-ons and saved targets. */
export function TargetLibrary({
  catalog,
  catalogError,
  target,
  onTarget,
  measured = [],
  predicted,
  savedTargets = [],
  onSaveAs,
  onDeleteSaved,
  onCustom,
  compareChoice: keptChoice,
  onCompareChoice,
  applied,
  header,
  footer,
}: TargetLibraryProps) {
  const [pro, setPro] = useState(false)
  const [localChoice, setLocalChoice] = useState<string | null>(null)
  const compareChoice = onCompareChoice ? keptChoice : localChoice
  const setCompareChoice = onCompareChoice ?? setLocalChoice
  const ids = useId()

  const groups = useMemo(() => roomCardGroups(catalog ?? [], pro), [catalog, pro])
  const addOns = useMemo(() => roomAddOns(catalog ?? []), [catalog])
  const presetCards = groups.flatMap((group) => group.cards).filter((card) => isRoomPreset(card.id))
  const compareOptions = presetCards.filter((card) => card.id !== target.preset)
  // Until the person picks, compare with the first other card (the board's Natural slope).
  const compare = comparePreset(presetCards, target, compareChoice)

  const curves = useRoomCardCurves(presetCards.map((card) => card.id))
  const targetCurve = useRoomTargetCurve(target)
  const compareCurve = useRoomTargetCurve(compare ? buildRoomTarget(compare) : null)
  const predictedCurve = useMemo(
    () => predicted ?? predictTowardTarget(measured, targetCurve),
    [predicted, measured, targetCurve],
  )

  const cardName =
    catalog?.find((card) => card.id === target.preset)?.name ?? roomPresetName(target.preset)
  const title = target.custom ? 'Custom' : isPersonalised(target) ? 'Your target' : cardName
  const compareName = compare
    ? (catalog?.find((card) => card.id === compare)?.name ?? roomPresetName(compare))
    : null

  const chosen = catalog?.find((card) => card.id === target.preset)
  const compareSelect = (
    <label className="flex items-center gap-2 text-[12px] text-[var(--nf-color-text-secondary)]">
      Compare with
      <Select value={compare ?? NO_COMPARE} onValueChange={(value) => setCompareChoice(value)}>
        <SelectTrigger className="w-[180px]" aria-label="Compare with">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={NO_COMPARE}>None</SelectItem>
          {compareOptions.map((card) => (
            <SelectItem key={card.id} value={card.id}>
              {card.name}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </label>
  )

  return (
    <>
      {header?.(title, compareSelect)}
      <div className={TARGET_COLUMNS}>
        <div className={TARGET_LIST_BOX}>
          <section className={TARGET_LIST} aria-labelledby={`${ids}-targets`}>
            <h2 id={`${ids}-targets`} className="sr-only">
              Targets
            </h2>
            <div className="-mx-1 flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto px-1 max-md:max-h-[420px]">
              {catalogError && (
                <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
                  Could not load targets: {catalogError}
                </p>
              )}
              {!catalog && !catalogError && <p className="nf-meta">Loading targets…</p>}
              {groups.map((group) => (
                <TargetGroup key={group.group} label={group.label}>
                  {group.cards.map((card) => {
                    // QA overlays are tolerance windows, not targets to design toward.
                    if (!isRoomPreset(card.id)) {
                      return (
                        <div key={card.id} className="px-2.5 py-1">
                          <p className="text-[13px] font-medium">{card.name}</p>
                          <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                            {card.description}
                          </p>
                        </div>
                      )
                    }
                    const preset = card.id
                    return (
                      <TargetRow
                        key={card.id}
                        name={card.name}
                        points={curves[card.id]}
                        pressed={card.id === target.preset && !target.custom}
                        applied={
                          applied !== undefined && !applied.custom && applied.preset === preset
                        }
                        tags={
                          (card.default || card.pro) && (
                            <>
                              {card.default && <span className="nf-tag">Default</span>}
                              {card.pro && <span className="nf-tag">Pro</span>}
                            </>
                          )
                        }
                        onClick={() => onTarget(withRoomPreset(target, preset))}
                      />
                    )
                  })}
                </TargetGroup>
              ))}
              <SavedTargetList
                saved={savedTargets}
                target={target}
                applied={applied}
                onTarget={onTarget}
                onDelete={onDeleteSaved}
              />
              {pro && (
                <p className="px-2.5 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  Pro curves add studio, cinema and QA overlay curves. Measuring works the same.
                </p>
              )}
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-ink-line)] pt-2.5">
              <Button variant="secondary" size="sm" onClick={onCustom} disabled={!onCustom}>
                <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
                Custom target
              </Button>
              <label className="flex min-h-7 items-center gap-2 text-[12px] font-medium">
                Pro curves
                <Switch checked={pro} onCheckedChange={setPro} aria-label="Pro curves" />
              </label>
              <p className="text-[10.5px] leading-[14px] text-[var(--nf-color-text-tertiary)]">
                Harman, Brüel &amp; Kjær and Dolby are trademarks of their owners; Neutrafi is not
                affiliated.
              </p>
            </div>
          </section>
        </div>

        <div className="flex min-w-0 flex-col gap-3">
          <section
            className="nf-card flex flex-1 flex-col !p-4"
            aria-label={header ? `Curve of ${title}` : undefined}
            aria-labelledby={header ? undefined : `${ids}-graph`}
          >
            {!header && (
              <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
                <h2
                  id={`${ids}-graph`}
                  data-testid="target-graph-title"
                  className="text-[14px] font-semibold leading-5"
                >
                  {title}
                </h2>
                {compareSelect}
              </div>
            )}
            <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-1">
              <p className="min-w-0 max-w-[60ch] flex-1 text-[12px] leading-4 text-[var(--nf-color-text-secondary)]">
                {!target.custom && chosen
                  ? title === chosen.name
                    ? chosen.description
                    : `${chosen.name}: ${chosen.description}`
                  : ''}
              </p>
              <div
                className="flex flex-wrap justify-end gap-x-4 gap-y-1"
                data-testid="target-legend"
              >
                <LegendItem colour="var(--nf-color-chart-series-corrected)" label="Predicted" />
                <LegendItem colour="var(--nf-color-chart-series-target)" label={title} dashed />
                {compareName && (
                  <LegendItem
                    colour="var(--nf-color-chart-series-right)"
                    label={compareName}
                    dotted
                  />
                )}
                {measured.length > 0 && (
                  <LegendItem colour="var(--nf-color-chart-series-measured)" label="Measured" />
                )}
              </div>
            </div>
            <div className="relative mt-2 min-h-[220px] flex-1">
              <div className="absolute inset-0">
                <ResponseCurve
                  response={predictedCurve}
                  target={targetCurve}
                  compare={compareCurve}
                  measured={measured}
                  height="100%"
                  ariaLabel={`Predicted result, ${title}${compareName ? `, ${compareName}` : ''} and measured`}
                />
              </div>
            </div>
          </section>

          <section className="nf-card flex flex-col gap-2.5 !px-4 !py-3" aria-label="Fine-tune">
            <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-5">
              {(['bassDb', 'trebleDb'] as const).map((key) => {
                const label = key === 'bassDb' ? 'Bass' : 'Treble'
                return (
                  <div key={key}>
                    <div className="flex items-baseline justify-between gap-2">
                      <label className="text-[13px] font-semibold" htmlFor={`${ids}-${key}`}>
                        {label}
                      </label>
                      <span className="text-[12.5px] tabular-nums text-[var(--nf-color-text-secondary)]">
                        {formatDb(target.fineTune[key])}
                      </span>
                    </div>
                    <Slider
                      id={`${ids}-${key}`}
                      className="mt-1.5"
                      min={FINE_TUNE_RANGE_DB.min}
                      max={FINE_TUNE_RANGE_DB.max}
                      step={FINE_TUNE_STEP_DB}
                      value={[target.fineTune[key]]}
                      onValueChange={([value]) => onTarget(withFineTune(target, { [key]: value }))}
                      thumbLabel={label}
                    />
                  </div>
                )
              })}
            </div>
            <div className="flex flex-wrap items-center gap-2">
              {addOns.length > 0 && (
                <div
                  className="flex flex-wrap items-center gap-2"
                  role="group"
                  aria-label="Add-ons"
                >
                  <span className="text-[12px] text-[var(--nf-color-text-secondary)]">Add-ons</span>
                  {addOns.map((addOn) => {
                    const on = addOnActive(target, addOn.id)
                    return (
                      <button
                        key={addOn.id}
                        type="button"
                        aria-pressed={on}
                        title={addOn.description}
                        onClick={() => onTarget(withAddOn(target, addOn.id, !on))}
                        className="nf-tile flex min-h-7 items-center gap-1.5 !rounded-full px-3 text-[12px] font-medium"
                      >
                        {on ? (
                          <Check className="h-3.5 w-3.5" aria-hidden="true" />
                        ) : (
                          <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                        )}
                        {addOn.name}
                      </button>
                    )
                  })}
                </div>
              )}
              {onSaveAs && <SaveTargetAs saved={savedTargets} onSaveAs={onSaveAs} />}
            </div>
            <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Fine-tune makes “Your target”. The target in the list stays as it is.
            </p>
          </section>
          {footer}
        </div>
      </div>
    </>
  )
}
