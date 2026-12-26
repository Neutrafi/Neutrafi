import type { ComponentProps } from 'react'
import { vi } from 'vitest'
import { defaultUiState } from '@/lib/eq'
import { DEFAULT_TARGET_VALUES } from '@/lib/target'
import type { ProfileSummary } from '@/types'
import type { HomePage } from '@/pages/HomePage'

export const ROOM_SUMMARY: ProfileSummary = {
  id: 'room-living-room',
  name: 'Living room',
  kind: 'room',
  meta: 'Speaker & room',
}

export const FLAT_SUMMARY: ProfileSummary = {
  id: 'flat',
  name: 'Flat',
  kind: 'flat',
  meta: 'No correction',
}

/** Home with a room correction and a flat EQ. */
export function homeProps(
  over: Partial<ComponentProps<typeof HomePage>> = {},
): ComponentProps<typeof HomePage> {
  return {
    eq: {
      snapshot: defaultUiState(),
      loadError: null,
      refresh: vi.fn(),
      setGraphicBand: vi.fn(),
      loadEntry: vi.fn(() => Promise.resolve()),
      setEntry: vi.fn(() => Promise.resolve()),
    },
    correction: null,
    targetValues: DEFAULT_TARGET_VALUES,
    targetPreset: 'preference',
    summary: ROOM_SUMMARY,
    profiles: [ROOM_SUMMARY, FLAT_SUMMARY],
    onProfileSelect: vi.fn(),
    onSaveHeadphoneProfile: vi.fn(() => Promise.resolve()),
    onOpenTarget: vi.fn(),
    onTabChange: vi.fn(),
    ...over,
  }
}
