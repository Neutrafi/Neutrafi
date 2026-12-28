import { USER_FILE_DEVICE_ID } from '@/lib/emulation'

// Line drawings in a 200 × 120 box, as in the design file.
const rect = (x: number, y: number, w: number, h: number, r: number) =>
  `M${x + r} ${y} H${x + w - r} Q${x + w} ${y} ${x + w} ${y + r} V${y + h - r} Q${x + w} ${y + h} ${x + w - r} ${y + h} H${x + r} Q${x} ${y + h} ${x} ${y + h - r} V${y + r} Q${x} ${y} ${x + r} ${y} Z`
const circle = (cx: number, cy: number, r: number) =>
  `M${cx + r} ${cy} A${r} ${r} 0 1 1 ${cx - r} ${cy} A${r} ${r} 0 1 1 ${cx + r} ${cy} Z`

const ART: Record<string, string[]> = {
  yours: ['M24 60 H52 L62 34 L78 92 L94 14 L110 104 L126 40 L138 76 L148 60 H176'],
  laptop: [
    rect(40, 16, 120, 78, 8),
    'M18 104 H182 Q178 112 168 112 H32 Q22 112 18 104 Z',
    'M88 24 H112',
  ],
  phone: [rect(72, 6, 56, 108, 12), 'M90 17 H110', 'M88 103 H112'],
  earbuds: [
    'M62 16 C80 16 90 30 87 44 C84 56 74 58 69 58 V102 Q69 110 61 110 Q53 110 53 102 V56 C38 50 34 36 41 27 Q48 16 62 16 Z',
    'M138 16 C120 16 110 30 113 44 C116 56 126 58 131 58 V102 Q131 110 139 110 Q147 110 147 102 V56 C162 50 166 36 159 27 Q152 16 138 16 Z',
    'M72 30 Q78 37 72 45',
    'M128 30 Q122 37 128 45',
  ],
  car: [
    'M46 90 H22 L18 86 V70 Q20 62 30 60 L54 55 L76 34 Q81 28 90 28 H130 Q139 28 145 35 L162 55 L174 58 Q184 61 184 72 V86 L180 90 H160',
    'M76 90 H130',
    circle(61, 90, 14),
    circle(145, 90, 14),
    'M82 37 L68 54 H106 V37 Z',
    'M115 37 V54 H150 L137 40 Q135 37 130 37 Z',
  ],
  club: [
    'M62 6 H138 L146 114 H54 Z',
    circle(100, 78, 26),
    circle(100, 78, 9),
    'M80 20 H120 L111 40 H89 Z',
  ],
  tv: [
    rect(26, 6, 148, 82, 6),
    'M100 88 V94',
    rect(40, 96, 120, 18, 9),
    circle(58, 105, 3),
    circle(142, 105, 3),
  ],
  cube: [
    rect(56, 36, 74, 74, 6),
    'M60 37 L82 16 H150 L129 37',
    'M150 16 V86 L129 109',
    circle(93, 73, 25),
    circle(93, 73, 8),
  ],
  [USER_FILE_DEVICE_ID]: [
    'M62 6 H118 L142 30 V114 H62 Z',
    'M118 6 V30 H142',
    'M76 76 Q84 52 92 72 Q100 96 108 76 Q116 56 128 68',
  ],
}

/** The drawing of a device, or of your sound for null. Decoration only. */
export function DeviceArt({
  device,
  className,
  strokeWidth = 1.25,
}: {
  device: string | null
  className?: string
  strokeWidth?: number
}) {
  return (
    <svg
      viewBox="0 0 200 120"
      className={className}
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {ART[device ?? 'yours']?.map((d) => (
        <path key={d} d={d} vectorEffect="non-scaling-stroke" />
      ))}
    </svg>
  )
}
