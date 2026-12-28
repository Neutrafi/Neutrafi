import { cn } from '@/lib/utils'

interface RoomPictureProps {
  /** Number of small spot dots around the seat. */
  spots: number
  className?: string
}

/** Decorative room seen from above: speakers, seat and listening spots. */
export function RoomPicture({ spots, className }: RoomPictureProps) {
  const room = { x: 1, y: 1, w: 478, h: 448 }
  const cx = room.x + room.w / 2
  const dx = Math.min(room.w * 0.3, room.h * 0.52)
  const sy = room.y + room.h * 0.17
  const seatY = room.y + room.h * 0.7
  const seatR = Math.min(room.h * 0.2, 54)
  const count = Math.max(0, Math.floor(spots))
  // A half ring over the seat; many dots get a wider and longer one, clear of the seat's label.
  const many = count > 6
  const span = many ? 260 : 180
  const ring = many ? 1.3 : 1
  const dots = Array.from({ length: count }, (_, index) => {
    const angle = 270 + (count <= 1 ? 0 : (index / (count - 1) - 0.5) * span)
    const rad = (angle * Math.PI) / 180
    return {
      x: cx + Math.cos(rad) * seatR * 1.25 * ring,
      y: seatY + Math.sin(rad) * seatR * ring,
    }
  })
  return (
    <svg
      viewBox="0 0 480 450"
      aria-hidden="true"
      focusable="false"
      className={cn('block w-full', className)}
    >
      <rect
        x={room.x}
        y={room.y}
        width={room.w}
        height={room.h}
        rx="16"
        fill="var(--nf-color-surface-base)"
        fillOpacity="0.35"
        stroke="var(--nf-color-text-primary)"
        strokeOpacity="0.22"
        strokeWidth="1.5"
      />
      {([-1, 1] as const).map((side) => {
        const px = cx + side * dx
        const angle = Math.atan2(seatY - sy, cx - px)
        const arc = (radius: number, spread: number) => {
          const x1 = px + radius * Math.cos(angle - spread)
          const y1 = sy + radius * Math.sin(angle - spread)
          const x2 = px + radius * Math.cos(angle + spread)
          const y2 = sy + radius * Math.sin(angle + spread)
          return `M${x1.toFixed(1)} ${y1.toFixed(1)} A${radius} ${radius} 0 0 1 ${x2.toFixed(1)} ${y2.toFixed(1)}`
        }
        return (
          <g key={side}>
            <line
              x1={px}
              y1={sy + 12}
              x2={cx}
              y2={seatY}
              stroke="var(--nf-color-text-primary)"
              strokeOpacity="0.22"
              strokeWidth="1.5"
              strokeDasharray="3 5"
              strokeLinecap="round"
            />
            {[26, 42, 58].map((radius, index) => (
              <path
                key={radius}
                d={arc(radius, 0.5)}
                fill="none"
                stroke="var(--nf-color-text-primary)"
                strokeOpacity={0.5 - index * 0.14}
                strokeWidth="1.5"
                strokeLinecap="round"
              />
            ))}
            <rect
              x={px - 15}
              y={sy - 13}
              width="30"
              height="26"
              rx="7"
              fill="var(--nf-color-text-primary)"
            />
            <circle cx={px} cy={sy} r="6" fill="var(--nf-color-surface-base)" fillOpacity="0.75" />
            <text
              x={px}
              y={sy - 24}
              textAnchor="middle"
              fontSize="11"
              fontWeight="600"
              fill="var(--nf-color-text-secondary)"
            >
              {side < 0 ? 'Left' : 'Right'}
            </text>
          </g>
        )
      })}
      <rect
        x={cx - 24}
        y={seatY - 18}
        width="48"
        height="36"
        rx="12"
        fill="var(--nf-color-text-primary)"
        fillOpacity="0.12"
        stroke="var(--nf-color-text-primary)"
        strokeOpacity="0.4"
        strokeWidth="1.5"
      />
      <circle
        cx={cx}
        cy={seatY}
        r="6"
        fill="var(--nf-color-text-primary)"
        stroke="var(--nf-color-text-primary)"
        strokeWidth="1.5"
      />
      {dots.map((dot, index) => (
        <circle
          key={index}
          cx={dot.x}
          cy={dot.y}
          r="5"
          fill="var(--nf-color-text-primary)"
          fillOpacity="0.12"
          stroke="var(--nf-color-text-primary)"
          strokeOpacity="0.6"
          strokeWidth="1.5"
        />
      ))}
      <text
        x={cx}
        y={seatY + 42}
        textAnchor="middle"
        fontSize="11"
        fontWeight="600"
        fill="var(--nf-color-text-secondary)"
      >
        Your seat
      </text>
    </svg>
  )
}
