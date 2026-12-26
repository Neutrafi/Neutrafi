import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import {
  isReminderDue,
  measuredAtFromProfile,
  readSnoozedUntil,
  snoozeReminder,
  useReminderMonths,
  wholeMonthsBetween,
} from '@/lib/reminder'
import type { Profile } from '@/types'

const monthsText = (months: number) => (months === 1 ? '1 month' : `${months} months`)

/**
 * Time-based reminder to measure the room again. The due date comes from the
 * profile's measurement date alone; it never listens to the room.
 */
export function ReMeasureNotice({
  profile,
  onMeasureAgain,
}: {
  profile: Profile | null
  onMeasureAgain: () => void
}) {
  const canMeasure = useHostPermissions()?.roomMeasurement !== false
  const [dismissed, setDismissed] = useState(false)
  const [reminderMonths] = useReminderMonths()
  const measuredAt = profile ? measuredAtFromProfile(profile) : null
  const now = new Date()
  const snoozedUntil = readSnoozedUntil()
  const snoozed = snoozedUntil !== null && snoozedUntil.getTime() > now.getTime()
  if (!profile || !measuredAt || dismissed || snoozed) return null
  if (!isReminderDue(now, measuredAt, reminderMonths)) return null
  return (
    <div
      role="status"
      className="nf-notice flex items-center gap-3 px-3.5 py-2.5"
      data-testid="re-measure-notice"
    >
      <p className="min-w-0 flex-1 text-[12px] leading-[18px]">
        {`It has been ${monthsText(wholeMonthsBetween(measuredAt, now))} since you measured ${profile.name}. Rooms and speakers drift.`}
      </p>
      <Button size="sm" disabled={!canMeasure} onClick={onMeasureAgain}>
        Measure again
      </Button>
      <Button
        size="sm"
        variant="ghost"
        onClick={() => {
          snoozeReminder(new Date())
          setDismissed(true)
        }}
      >
        Later
      </Button>
    </div>
  )
}
