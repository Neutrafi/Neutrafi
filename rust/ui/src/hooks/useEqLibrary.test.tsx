import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, expect, it } from 'vitest'
import { defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { useEqLibrary } from './useEqLibrary'

beforeEach(() => resetMockBackend())

it('shows a change of the library everywhere it is on screen', async () => {
  const { result } = renderHook(() => [useEqLibrary(), useEqLibrary()] as const)
  await waitFor(() => expect(result.current[1].loaded).toBe(true))
  await act(async () => {
    await result.current[0].save({ name: 'Vocal', kind: 'my', eq: defaultSettings() })
  })
  await waitFor(() => expect(result.current[1].entries.map(({ name }) => name)).toEqual(['Vocal']))
  await act(() => result.current[1].remove(result.current[1].entries[0]))
  await waitFor(() => expect(result.current[0].entries).toEqual([]))
})
