import { mapSummary, moveArrow, seatLabelBeside } from '../TopDownMap'

describe('mapSummary', () => {
  test('names the spot, the direction and the uncertainty in centimetres', () => {
    expect(
      mapSummary({ id: 'p1', label: 'Seat 2', xM: 1, yM: 2, status: 'current' as never }, 90, 0.12),
    ).toBe(
      'Top-down map. Current spot Seat 2. Direction 90 degrees. Position uncertainty plus or minus 12 cm.',
    )
  })

  test('says so when there is no spot or direction yet', () => {
    expect(mapSummary(undefined, undefined, 0.05)).toBe(
      'Top-down map. No current spot. Position uncertainty plus or minus 5 cm.',
    )
  })
})

describe('moveArrow', () => {
  test('comes from the move direction and stops at the outer ring', () => {
    // A move to the right: the arrow lies left of the spot and points right.
    const arrow = moveArrow(100, 100, 90, 18, 100)
    expect(arrow.head[0].x).toBeCloseTo(82)
    expect(arrow.head[0].y).toBeCloseTo(100)
    expect(arrow.tail.x).toBeCloseTo(62)
  })

  test('is shorter when the spot before is near', () => {
    expect(moveArrow(100, 100, 90, 18, 36).tail.x).toBeCloseTo(72)
  })
})

describe('seatLabelBeside', () => {
  test('moves the label only for a spot just below the seat', () => {
    const seat = { x: 175, y: 174 }
    expect(seatLabelBeside(seat, [{ x: 175, y: 196 }])).toBe(true)
    expect(
      seatLabelBeside(seat, [
        { x: 175, y: 160 },
        { x: 127, y: 196 },
      ]),
    ).toBe(false)
  })
})
