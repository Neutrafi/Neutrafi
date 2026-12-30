import { act } from 'react'
import { SafeAreaProvider } from 'react-native-safe-area-context'
import { createRoot, type TestInstance } from 'test-renderer'

import { ProfilePicker } from '../ProfilePicker'

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

const metrics = {
  frame: { x: 0, y: 0, width: 390, height: 844 },
  insets: { top: 47, left: 0, right: 0, bottom: 34 },
}

/** The label of every button, with the labels of the buttons around it. */
function buttons(root: ReturnType<typeof createRoot>): string[] {
  const out: string[] = []
  const walk = (node: TestInstance, around: string) => {
    for (const child of node.children) {
      if (typeof child === 'string') continue
      const { accessible, accessibilityLabel } = child.props as Record<string, unknown>
      const path = accessible ? `${around}/${String(accessibilityLabel)}` : around
      if (accessible) out.push(path)
      walk(child as TestInstance, path)
    }
  }
  walk(root.container as unknown as TestInstance, '')
  return out
}

describe('ProfilePicker', () => {
  // iOS hides everything inside an accessible element from VoiceOver.
  it('puts no choice inside another button', () => {
    const rows = [
      { id: 'a', name: 'Studio room', detail: 'Speaker & room', active: true },
      { id: 'b', name: 'Flat', detail: 'No correction', active: false },
    ]
    const root = createRoot()
    act(() => {
      root.render(
        <SafeAreaProvider initialMetrics={metrics}>
          <ProfilePicker
            visible
            title="Profile"
            rows={rows}
            onSelect={jest.fn()}
            onClose={jest.fn()}
          />
        </SafeAreaProvider>,
      )
    })
    expect(buttons(root)).toEqual(['/Close', '/Use Studio room', '/Use Flat', '/Cancel'])
    act(() => root.unmount())
  })
})
