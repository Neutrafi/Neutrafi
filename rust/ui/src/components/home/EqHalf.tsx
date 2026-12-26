import { SlidersVertical } from 'lucide-react'
import { useRef } from 'react'
import { MenuButton } from '@/components/eq/MenuButton'
import { HomeHalf, MenuName, NAME_BUTTON } from '@/components/home/HomeHalf'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import type { EqEntry } from '@/hooks/useEqEntry'
import { defaultSettings, formatHz, heardBands, sameEq } from '@/lib/eq'
import { eqName } from '@/lib/yourSound'
import { navigateTo } from '@/onboarding/navigation'
import { GRAPHIC_FREQUENCIES, type GlobalEq } from '@/types'

/** "+4.5", and "+12" where a fourth sign would not fit over the fader. */
function gainText(db: number): string {
  const rounded = Math.round(db * 10) / 10
  if (rounded === 0) return '0'
  const size = Math.abs(rounded)
  const sign = rounded > 0 ? '+' : '−'
  return `${sign}${size.toFixed(size < 10 ? 1 : 0)}`
}

/**
 * The EQ of the output on screen, ready to change: ten faders that are heard at
 * once. At zero they are no EQ yet; the first move makes one.
 */
export function EqHalf({
  settings,
  entry,
  loadError,
  onRetry,
  onGraphicBand,
  onImport,
}: {
  settings: GlobalEq
  entry: EqEntry
  loadError: string | null
  onRetry: () => void
  onGraphicBand: (index: number, gainDb: number) => void
  onImport: () => void
}) {
  const openRef = useRef<HTMLButtonElement>(null)
  const { library, selected, notice } = entry
  const untouched = selected === null && sameEq(settings, defaultSettings())
  const unsaved = entry.dirty && !untouched
  const bands = heardBands(settings).length

  const save = async () => {
    // Save goes away and would drop the focus.
    if (await entry.save()) openRef.current?.focus()
  }

  if (loadError) {
    return (
      <HomeHalf label="EQ" icon={SlidersVertical} testId="home-eq">
        <div role="alert" className="mt-2 flex flex-col items-start gap-3">
          <p className="text-[13px] font-semibold">Your EQ could not be loaded.</p>
          <p className="text-[12px] leading-4 text-[var(--nf-color-text-secondary)]">{loadError}</p>
          <Button onClick={onRetry}>Retry</Button>
        </div>
      </HomeHalf>
    )
  }

  return (
    <HomeHalf
      label="EQ"
      icon={SlidersVertical}
      testId="home-eq"
      actions={
        <>
          <Button
            ref={openRef}
            variant={unsaved || untouched ? 'secondary' : 'default'}
            onClick={() => navigateTo('sound')}
          >
            Open EQ
          </Button>
          {unsaved && <Button onClick={() => void save()}>Save</Button>}
        </>
      }
    >
      <div className="-ml-1.5 flex min-w-0 items-center gap-1.5">
        <MenuButton
          label={`EQ: ${eqName(settings, selected)}`}
          variant="ghost"
          align="left"
          className={NAME_BUTTON}
          items={[
            ...library.entries.map((saved) => ({
              id: saved.id,
              label: saved.name,
              checked: saved.id === selected?.id,
              onSelect: () => void entry.loadEntry(saved),
            })),
            { label: 'New EQ', onSelect: () => void entry.newEq() },
            { label: 'Import…', onSelect: onImport },
          ]}
        >
          <MenuName>{eqName(settings, selected)}</MenuName>
        </MenuButton>
        {unsaved && (
          <span className="shrink-0 text-[12px] text-[var(--nf-color-text-secondary)]">
            {selected ? 'unsaved edits' : 'not saved'}
          </span>
        )}
      </div>
      {bands > 0 && (
        <p className="text-[12px] leading-4 text-[var(--nf-color-text-secondary)]">
          {bands === 1 ? '1 parametric band also plays' : `${bands} parametric bands also play`}
        </p>
      )}
      {(notice || library.error) && (
        <p
          role="alert"
          className="text-[12px] leading-4 text-[var(--nf-color-feedback-warning)] [overflow-wrap:anywhere]"
        >
          {notice || library.error}
        </p>
      )}

      <div className="-mx-1.5 mt-3 grid min-h-[132px] flex-1 grid-cols-10">
        {GRAPHIC_FREQUENCIES.map((frequency, index) => {
          const value = settings.graphic.bandsDb[index] ?? 0
          return (
            <div key={frequency} className="flex min-w-0 flex-col items-center gap-2.5">
              <span
                className="text-[10.5px] font-semibold leading-3 tabular-nums"
                data-testid={`home-gain-${index}`}
              >
                {gainText(value)}
              </span>
              <span className="relative w-6 flex-1">
                <Slider
                  orientation="vertical"
                  min={-12}
                  max={12}
                  step={0.1}
                  value={[value]}
                  onValueChange={([next]) => onGraphicBand(index, next)}
                  thumbLabel={`${formatHz(frequency)} Hz gain`}
                  className="absolute inset-0"
                />
              </span>
              <span className="text-[10.5px] leading-3 tabular-nums text-[var(--nf-color-text-tertiary)]">
                {formatHz(frequency)}
              </span>
            </div>
          )
        })}
      </div>
    </HomeHalf>
  )
}
