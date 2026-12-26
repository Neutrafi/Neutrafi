import { act, renderHook, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { mockInvoke, patchMockSync, resetSyncMock, setMockSync } from '@/lib/mock'
import type { SyncState } from '@/lib/syncApi'
import { transport } from '@/lib/transport'
import { retrySync, useSync } from './useSync'

afterEach(() => {
  vi.restoreAllMocks()
  resetSyncMock()
})

describe('useSync', () => {
  it('reads the state once and follows every change', async () => {
    setMockSync('on')
    const invoke = vi.spyOn(transport, 'invoke')
    const first = renderHook(() => useSync())
    const second = renderHook(() => useSync())
    await waitFor(() => expect(first.result.current.state?.phase.kind).toBe('on'))
    act(() => patchMockSync({ unsynced: 5 }))
    expect(first.result.current.state?.unsynced).toBe(5)
    expect(second.result.current.state).toBe(first.result.current.state)
    expect(invoke).toHaveBeenCalledTimes(1)
  })

  it('keeps the newer event when the first answer comes late', async () => {
    setMockSync('on')
    const old = await mockInvoke<SyncState>('sync_state')
    let answer: (state: SyncState) => void = () => {}
    vi.spyOn(transport, 'invoke').mockReturnValue(
      new Promise((resolve) => (answer = resolve as typeof answer)),
    )
    const { result } = renderHook(() => useSync())
    await act(async () => {})
    act(() => patchMockSync({ unsynced: 7 }))
    await act(async () => answer(old))
    expect(result.current.state?.unsynced).toBe(7)
  })

  it('keeps the sentence of an error, and reads again on request', async () => {
    vi.spyOn(transport, 'invoke').mockRejectedValueOnce({ code: 'x', message: 'No folder.' })
    const { result } = renderHook(() => useSync())
    await waitFor(() => expect(result.current.error).toBe('No folder.'))
    act(() => retrySync())
    await waitFor(() => expect(result.current.state?.phase.kind).toBe('off'))
    expect(result.current.error).toBeNull()
  })
})
