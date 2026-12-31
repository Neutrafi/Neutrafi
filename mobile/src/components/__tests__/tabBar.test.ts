import { barInset } from '../TabBar'

describe('TabBar', () => {
  it('keeps the phone margin and centres the bar on a wide screen', () => {
    expect(barInset(440)).toBe(20)
    expect(barInset(1032)).toBe(216)
  })
})
