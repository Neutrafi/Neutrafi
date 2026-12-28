import { ChevronRight, Plus, Upload } from 'lucide-react'
import { MiniCurve } from '@/components/home/MiniCurve'
import { Button } from '@/components/ui/button'
import {
  formatTargetDb,
  TARGET_PRESETS,
  targetResponsePoints,
  type TargetPresetId,
} from '@/lib/target'

/** Over the flat line while there are no bands and nothing is saved. */
export function FirstBand({ onAdd, onImport }: { onAdd: () => void; onImport: () => void }) {
  return (
    // Lets a double-click beside the buttons reach the graph.
    <div className="pointer-events-none absolute inset-x-4 top-[18%] flex flex-col items-center gap-3 text-center">
      <p className="text-[18px] font-semibold">Double-click the graph to add your first band.</p>
      <div className="pointer-events-auto flex flex-wrap justify-center gap-2.5">
        <Button onClick={onAdd}>
          <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          Add band
        </Button>
        <Button variant="secondary" onClick={onImport}>
          <Upload className="h-3.5 w-3.5" aria-hidden="true" />
          Import…
        </Button>
      </div>
    </div>
  )
}

/** The target presets as cards; one opens the Target page with that preset. */
export function StartTargets({ onTarget }: { onTarget: (id: TargetPresetId) => void }) {
  return (
    <section aria-label="Start from a target">
      <h2 className="nf-group-label px-1">Or start from a target</h2>
      <div className="mt-2 grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
        {TARGET_PRESETS.map(({ id, name, values }) => (
          <button
            key={id}
            type="button"
            onClick={() => onTarget(id)}
            className="nf-card flex min-w-0 flex-col gap-1 !p-3.5 text-left hover:brightness-110"
          >
            <MiniCurve lines={[{ points: targetResponsePoints(values) }]} className="mb-1 h-12" />
            <span className="truncate text-[14px] font-semibold">{name}</span>
            <span className="flex items-center justify-between gap-2 text-[11.5px] tabular-nums text-[var(--nf-color-text-secondary)]">
              Bass {formatTargetDb(values.bassDb, 0)} · Tilt {formatTargetDb(values.tiltDb, 0)}
              <ChevronRight className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            </span>
          </button>
        ))}
      </div>
    </section>
  )
}
