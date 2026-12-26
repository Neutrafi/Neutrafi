import { useEffect, useState } from 'react'
import { loadMicLibrary, type MicLibrary } from '@/lib/micLibrary'

/** The microphone files, also after a change on another screen or computer. */
export function useMicLibrary(): MicLibrary {
  const [library, setLibrary] = useState(loadMicLibrary)
  useEffect(() => {
    const refresh = () => setLibrary(loadMicLibrary())
    refresh()
    window.addEventListener('neutrafi:mics-changed', refresh)
    return () => window.removeEventListener('neutrafi:mics-changed', refresh)
  }, [])
  return library
}
