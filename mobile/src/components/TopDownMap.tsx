import { View } from 'react-native'
import Svg, { Circle, G, Line, Polygon, Rect, Text as SvgText } from 'react-native-svg'

import { useTheme } from '../theme/ThemeProvider'
import { alpha } from '../theme/tokens'
import { well } from './ui'
import type { MapPoint, SurveyMap } from '../protocol/types'

// View box in points at the 390 pt reference width, so stroke and text sizes are real.
const W = 350
const H = 250
const PAD = 16

/** v1.3 measure ring from `remote_view.data.rings`; positions guide only. */
export interface MapRing {
  xM: number
  yM: number
  radiusM: number
  state: 'next' | 'todo' | 'done'
}

/** v1.3 live dot from `position_update`. */
export interface MapDot {
  xM: number
  yM: number
  uncertaintyM: number
  tracking?: 'ok' | 'searching' | 'lost'
  still?: boolean
}

/** One sentence for screen readers: the point, the direction and the position uncertainty. */
export function mapSummary(
  current: MapPoint | undefined,
  directionDeg: number | undefined,
  uncertaintyRadiusM: number,
): string {
  const point = current ? `Current spot ${current.label}.` : 'No current spot.'
  const direction =
    directionDeg === undefined ? '' : ` Direction ${Math.round(directionDeg)} degrees.`
  return `Top-down map. ${point}${direction} Position uncertainty plus or minus ${Math.round(uncertaintyRadiusM * 100)} cm.`
}

/**
 * The move to the current spot: it comes from the spot before and its tip stops at the current
 * spot's outer ring. `nearest` is the distance to the closest other spot, which it keeps clear of.
 */
export function moveArrow(
  x: number,
  y: number,
  directionDeg: number,
  ring: number,
  nearest: number,
) {
  const rad = (directionDeg * Math.PI) / 180
  const ux = Math.sin(rad)
  const uy = -Math.cos(rad)
  const length = Math.min(20, Math.max(10, nearest - ring - 11))
  const back = (distance: number, side = 0) => ({
    x: x - ux * distance - uy * side,
    y: y - uy * distance + ux * side,
  })
  return {
    tail: back(ring + length),
    neck: back(ring + 4),
    head: [back(ring), back(ring + 6, 5), back(ring + 6, -5)],
  }
}

/** The seat label goes beside the dot when a spot lies just below it. */
export function seatLabelBeside(
  seat: { x: number; y: number },
  spots: Array<{ x: number; y: number }>,
): boolean {
  return spots.some(
    (spot) => Math.abs(spot.x - seat.x) < 24 && spot.y > seat.y && spot.y - seat.y < 40,
  )
}

export function TopDownMap({
  map,
  current,
  uncertaintyRadiusM = 0.12,
  directionDeg,
  height = 270,
  rings,
  dot,
}: {
  map: SurveyMap
  current?: MapPoint
  uncertaintyRadiusM?: number
  directionDeg?: number
  height?: number
  rings?: MapRing[]
  dot?: MapDot | null
}) {
  const { theme } = useTheme()
  const sx = (x: number) => PAD + (x / Math.max(map.widthM, 0.1)) * (W - PAD * 2)
  const sy = (y: number) => PAD + (y / Math.max(map.heightM, 0.1)) * (H - PAD * 2)
  const scale = Math.min(
    (W - PAD * 2) / Math.max(map.widthM, 0.1),
    (H - PAD * 2) / Math.max(map.heightM, 0.1),
  )
  const currentX = current ? sx(current.xM) : 0
  const currentY = current ? sy(current.yM) : 0
  const radius = Math.max(8, uncertaintyRadiusM * scale)
  const arrow =
    current !== undefined && directionDeg !== undefined
      ? moveArrow(
          currentX,
          currentY,
          directionDeg,
          radius + 10,
          Math.min(
            ...map.points
              .filter((point) => point.id !== current.id)
              .map((point) => Math.hypot(sx(point.xM) - currentX, sy(point.yM) - currentY)),
          ),
        )
      : null
  const seatX = sx(map.seat.xM)
  const seatY = sy(map.seat.yM)
  const besideSeat = seatLabelBeside(
    { x: seatX, y: seatY },
    [...map.points, ...(rings ?? [])].map((spot) => ({ x: sx(spot.xM), y: sy(spot.yM) })),
  )

  const gridX = Array.from({ length: Math.floor(map.widthM) + 1 }, (_, index) => index)
  const gridY = Array.from({ length: Math.floor(map.heightM) + 1 }, (_, index) => index)

  const ink = theme.color.ink
  const accent = theme.color.accent
  const glowK = theme.glowK

  return (
    <View
      accessibilityRole="image"
      accessibilityLabel={mapSummary(current, directionDeg, uncertaintyRadiusM)}
      style={[well(theme, theme.radius.card), { height, overflow: 'hidden' }]}
    >
      <Svg width="100%" height={height} viewBox={`0 0 ${W} ${H}`}>
        <Rect
          x={sx(0)}
          y={sy(0)}
          width={sx(map.widthM) - sx(0)}
          height={sy(map.heightM) - sy(0)}
          fill={alpha(ink, 0.04)}
          stroke={alpha(ink, 0.22)}
          strokeWidth={1.5}
          rx={12}
        />
        {gridX.map((value) => (
          <Line
            key={`gx-${value}`}
            x1={sx(value)}
            y1={sy(0)}
            x2={sx(value)}
            y2={sy(map.heightM)}
            stroke={theme.color.grid}
            strokeWidth={1}
          />
        ))}
        {gridY.map((value) => (
          <Line
            key={`gy-${value}`}
            x1={sx(0)}
            y1={sy(value)}
            x2={sx(map.widthM)}
            y2={sy(value)}
            stroke={theme.color.grid}
            strokeWidth={1}
          />
        ))}

        <Line
          x1={sx(0)}
          y1={sy(map.heightM / 2)}
          x2={sx(map.widthM)}
          y2={sy(map.heightM / 2)}
          stroke={alpha(ink, 0.14)}
          strokeWidth={1}
          strokeDasharray="4 6"
        />
        <Line
          x1={sx(map.widthM / 2)}
          y1={sy(0)}
          x2={sx(map.widthM / 2)}
          y2={sy(map.heightM)}
          stroke={alpha(ink, 0.14)}
          strokeWidth={1}
          strokeDasharray="4 6"
        />

        {map.speakers.map((speaker) => (
          <G key={speaker.id}>
            <Circle
              cx={sx(speaker.xM)}
              cy={sy(speaker.yM)}
              r={15}
              fill={alpha(ink, theme.mode === 'dark' ? 0.12 : 0.06)}
              stroke={alpha(ink, 0.3)}
              strokeWidth={1.5}
            />
            <SvgText
              x={sx(speaker.xM)}
              y={sy(speaker.yM) + 4}
              fontSize={12}
              fontWeight="600"
              fill={ink}
              textAnchor="middle"
            >
              {speaker.label}
            </SvgText>
          </G>
        ))}

        <G>
          <Circle cx={seatX} cy={seatY} r={4} fill={theme.color.inkTertiary} />
          <SvgText
            x={besideSeat ? seatX + 13 : seatX}
            y={besideSeat ? seatY + 8 : seatY + 17}
            fontSize={11}
            fill={theme.color.inkTertiary}
            textAnchor={besideSeat ? 'start' : 'middle'}
          >
            seat
          </SvgText>
        </G>

        {rings?.map((ring, index) => {
          const cx = sx(ring.xM)
          const cy = sy(ring.yM)
          const ringRadius = Math.max(10, ring.radiusM * scale)
          if (ring.state === 'done') {
            return <Circle key={`ring-${index}`} cx={cx} cy={cy} r={6} fill={accent} />
          }
          if (ring.state === 'next') {
            return (
              <G key={`ring-${index}`}>
                <Circle
                  cx={cx}
                  cy={cy}
                  r={ringRadius}
                  fill={alpha(accent, 0.14)}
                  stroke={accent}
                  strokeWidth={2}
                />
                <Circle
                  cx={cx}
                  cy={cy}
                  r={ringRadius + 8}
                  fill="none"
                  stroke={accent}
                  strokeWidth={1}
                  strokeDasharray="3 5"
                  opacity={0.5}
                />
              </G>
            )
          }
          return (
            <Circle
              key={`ring-${index}`}
              cx={cx}
              cy={cy}
              r={ringRadius}
              fill="none"
              stroke={alpha(ink, 0.25)}
              strokeWidth={1.5}
              strokeDasharray="4 4"
            />
          )
        })}

        {map.points.map((point) => {
          const isCurrent = current !== undefined && point.id === current.id
          const captured = point.status === 'captured'
          const cx = sx(point.xM)
          const cy = sy(point.yM)
          // Step badges: captured = lit accent disc, current = accent ring with glow, todo = faint ring.
          return (
            <G key={point.id}>
              {isCurrent ? (
                <>
                  <Circle
                    cx={cx}
                    cy={cy}
                    r={radius}
                    fill={alpha(accent, 0.12)}
                    stroke={accent}
                    strokeWidth={1}
                    strokeDasharray="4 3"
                    opacity={0.9}
                  />
                  <Circle
                    cx={cx}
                    cy={cy}
                    r={radius + 10}
                    fill="none"
                    stroke={accent}
                    strokeWidth={0.8}
                    strokeDasharray="2 5"
                    opacity={0.4}
                  />
                  <Circle cx={cx} cy={cy} r={18} fill={alpha(accent, 0.25 * glowK)} />
                </>
              ) : null}
              <Circle
                cx={cx}
                cy={cy}
                r={isCurrent ? 13 : 10}
                fill={captured ? accent : isCurrent ? theme.color.base : 'none'}
                stroke={captured || isCurrent ? accent : alpha(ink, 0.3)}
                strokeWidth={isCurrent ? 2.5 : 1.5}
              />
              <SvgText
                x={cx}
                y={cy + 4}
                fontSize={isCurrent ? 12 : 11}
                fontWeight="700"
                fill={
                  captured
                    ? theme.color.onAccent
                    : isCurrent
                      ? theme.color.accentInk
                      : theme.color.inkTertiary
                }
                textAnchor="middle"
              >
                {point.label}
              </SvgText>
            </G>
          )
        })}

        {dot ? (
          <G>
            <Circle
              cx={sx(dot.xM)}
              cy={sy(dot.yM)}
              r={Math.max(6, dot.uncertaintyM * scale)}
              fill={alpha(
                dot.tracking === 'ok' || dot.tracking === undefined ? accent : theme.signal.warning,
                0.12,
              )}
              stroke={alpha(
                dot.tracking === 'ok' || dot.tracking === undefined ? accent : theme.signal.warning,
                0.5,
              )}
              strokeWidth={1}
              strokeDasharray="3 3"
            />
            <Circle
              cx={sx(dot.xM)}
              cy={sy(dot.yM)}
              r={7}
              fill={
                dot.tracking === 'ok' || dot.tracking === undefined ? accent : theme.signal.warning
              }
              stroke={dot.still ? theme.signal.live : 'none'}
              strokeWidth={3}
            />
          </G>
        ) : null}

        {arrow ? (
          <G>
            <Line
              x1={arrow.tail.x}
              y1={arrow.tail.y}
              x2={arrow.neck.x}
              y2={arrow.neck.y}
              stroke={alpha(accent, 0.25 * glowK)}
              strokeWidth={7}
              strokeLinecap="round"
            />
            <Line
              x1={arrow.tail.x}
              y1={arrow.tail.y}
              x2={arrow.neck.x}
              y2={arrow.neck.y}
              stroke={accent}
              strokeWidth={2.5}
              strokeLinecap="round"
            />
            <Polygon points={arrow.head.map((p) => `${p.x},${p.y}`).join(' ')} fill={accent} />
          </G>
        ) : null}
      </Svg>
    </View>
  )
}
