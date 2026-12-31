import { useEffect, useLayoutEffect, useState } from 'react'
import { VolumeThrottle } from '@/lib/volumeThrottle'

interface Throttled<T> {
  /** Send the latest value of `key`, at most once per 30 ms. */
  (key: string, value: T): void
  /** Send what is waiting and resolve once it has arrived. */
  flush: () => Promise<unknown>
}

type Commit<T> = (key: string, value: T) => Promise<void>

function createThrottled<T>() {
  let commit: Commit<T> = () => Promise.resolve()
  const latest = new Map<string, T>()
  const throttles = new Map<string, VolumeThrottle>()
  const flush = () => Promise.all([...throttles.values()].map((throttle) => throttle.flush()))
  const send: Throttled<T> = Object.assign(
    (key: string, value: T) => {
      latest.set(key, value)
      let throttle = throttles.get(key)
      if (!throttle) {
        throttle = new VolumeThrottle({ commit: () => commit(key, latest.get(key) as T) })
        throttles.set(key, throttle)
      }
      throttle.push(0)
    },
    { flush },
  )
  return {
    send,
    setCommit: (next: Commit<T>) => {
      commit = next
    },
  }
}

/** One throttle per thing that is moved; what waits is sent on unmount. */
export function useThrottled<T>(commit: Commit<T>): Throttled<T> {
  const [{ send, setCommit }] = useState(() => createThrottled<T>())
  useLayoutEffect(() => {
    setCommit(commit)
  }, [commit, setCommit])
  useEffect(
    () => () => {
      void send.flush()
    },
    [send],
  )
  return send
}
