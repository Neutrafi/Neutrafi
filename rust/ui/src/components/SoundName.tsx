import { useEqLibrary } from '@/hooks/useEqLibrary'
import { eqName } from '@/lib/yourSound'
import type { OutputSound } from '@/types'

/** Without a correction, the EQ is what shapes the sound of the output. */
export function SoundName({ sound: { eq, eqEntry }, flat }: { sound: OutputSound; flat: string }) {
  const library = useEqLibrary()
  const name = eqName(eq, library.entries.find(({ id }) => id === eqEntry) ?? null)
  return name === 'Flat' ? flat : name
}
