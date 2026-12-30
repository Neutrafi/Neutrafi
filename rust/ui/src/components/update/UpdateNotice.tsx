import { Button } from '@/components/ui/button'
import { useUpdate } from '@/hooks/useUpdate'
import { UpdateButtons, UpdateProgress } from './UpdateParts'

/**
 * Home's quiet line about a new version. "Later" puts it away until there is a
 * newer one.
 */
export function UpdateNotice() {
  const update = useUpdate()
  const { status } = update
  if (!status?.available || (status.dismissed && !status.installing)) return null
  return (
    <section
      aria-label="Update"
      className="nf-notice flex flex-wrap items-center gap-x-3 gap-y-2 px-3.5 py-2.5"
      data-testid="update-notice"
    >
      <div className="min-w-0 flex-1 basis-52 text-[12px] leading-[18px]">
        <p role="status">{`Neutrafi ${status.available} is available`}</p>
        <UpdateProgress update={update} />
      </div>
      <UpdateButtons update={update}>
        <Button size="sm" variant="ghost" onClick={() => void update.dismiss()}>
          Later
        </Button>
      </UpdateButtons>
    </section>
  )
}
