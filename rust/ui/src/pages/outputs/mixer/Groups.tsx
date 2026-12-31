import type { Change, Control } from '@/lib/mixerApi'
import { ControlSet } from './Controls'

/**
 * The controls that belong to neither a strip nor the monitor, one closed
 * section for each group: a large interface has dozens.
 */
export function Groups({
  controls,
  onChange,
}: {
  controls: Control[]
  onChange: (change: Change) => void
}) {
  const groups = [...new Set(controls.flatMap(({ group }) => (group ? [group] : [])))]
  return groups.map((group) => (
    <details key={group} className="nf-card mt-3 !p-0">
      <summary className="cursor-pointer px-4 py-3 text-[13px] font-semibold">{group}</summary>
      <div
        role="group"
        aria-label={group}
        className="grid gap-x-6 gap-y-4 px-4 pb-4 [grid-template-columns:repeat(auto-fill,minmax(220px,1fr))]"
      >
        {controls
          .filter((control) => control.group === group)
          .map((control) => (
            <div key={control.id} className="flex flex-col justify-end gap-2">
              <ControlSet controls={[control]} onChange={onChange} />
            </div>
          ))}
      </div>
    </details>
  ))
}
