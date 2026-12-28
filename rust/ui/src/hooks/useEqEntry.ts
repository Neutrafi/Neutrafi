import { useState } from 'react'
import { useEqLibrary } from '@/hooks/useEqLibrary'
import { defaultSettings, sameEq } from '@/lib/eq'
import { applyImport, nextUntitledName, unsavedDraft, type ImportChoice } from '@/lib/eqLibrary'
import type { OnlineAttribution } from '@/lib/eqOnlineApi'
import type {
  EqLibraryDraft,
  EqLibraryEntry,
  GlobalEq,
  HeadphoneCorrection,
  UiState,
} from '@/types'
import { messageOf } from '@/lib/utils'

interface EqEntryDeps {
  snapshot: UiState
  /** Loads a library entry, or a new EQ for a null entry, into the editor and the engine. */
  onLoadEntry: (eq: GlobalEq, entryId: string | null, message: string) => Promise<void>
  /** Records the library entry the EQ belongs to; the sound does not change. */
  onEntry: (entryId: string | null) => Promise<void>
  onSaveHeadphoneProfile: (
    correction: HeadphoneCorrection,
    online?: OnlineAttribution,
  ) => Promise<unknown>
  /** Called before another EQ replaces the one in the editor. */
  onReplace?: () => void
}

/**
 * The library entry the EQ on screen belongs to: which one it is, whether it has
 * unsaved edits, and loading, saving and importing without losing any. The EQ
 * tab and Home share it.
 */
export function useEqEntry({
  snapshot: { settings, entryId },
  onLoadEntry,
  onEntry,
  onSaveHeadphoneProfile,
  onReplace,
}: EqEntryDeps) {
  const library = useEqLibrary()
  const [notice, setNotice] = useState('')
  const selected: EqLibraryEntry | null =
    library.entries.find((entry) => entry.id === entryId) ?? null

  /**
   * Saves unsaved edits as a My EQ entry before the editor is replaced.
   * Throws if that fails, so the caller can stop and nothing is lost.
   */
  const keepUnsaved = async () => {
    const draft = unsavedDraft(selected, settings, library.entries)
    if (!draft) return
    const kept = await library.save(draft)
    setNotice(`Kept your unsaved EQ as ${kept.name}.`)
  }

  /** Loads another EQ after keeping unsaved edits; reports and stops if they could not be kept. */
  const replaceWith = async (
    eq: GlobalEq,
    id: string | null,
    message: string,
    failure: string,
  ): Promise<void> => {
    setNotice('')
    try {
      await keepUnsaved()
    } catch (error) {
      setNotice(`Your unsaved EQ could not be saved, so nothing was replaced: ${messageOf(error)}`)
      return
    }
    onReplace?.()
    try {
      await onLoadEntry(eq, id, message)
    } catch (error) {
      setNotice(`${failure}: ${messageOf(error)}`)
    }
  }

  return {
    library,
    selected,
    /** Whether the EQ differs from its library entry, or has none. */
    dirty: selected === null || !sameEq(selected.eq, settings),
    notice,
    setNotice,

    loadEntry: (entry: EqLibraryEntry) =>
      replaceWith(entry.eq, entry.id, `Loaded ${entry.name}.`, `Could not load ${entry.name}`),

    newEq: () => replaceWith(defaultSettings(), null, 'New EQ loaded.', 'Could not start a new EQ'),

    /** Saves the EQ under its own name, or as a new entry. Whether it is saved now. */
    save: async (): Promise<boolean> => {
      const own = selected?.kind === 'my' ? selected : null
      const draft: EqLibraryDraft = {
        id: own?.id,
        name: own?.name ?? nextUntitledName(library.entries),
        kind: 'my',
        credit: selected?.credit,
        eq: settings,
      }
      setNotice('')
      try {
        await onEntry((await library.save(draft)).id)
        return true
      } catch (error) {
        setNotice(messageOf(error))
        return false
      }
    },

    /** Runs what was chosen in the import sheet; throws when it fails, for the sheet to show. */
    importChoice: async (choice: ImportChoice) => {
      // An EQ import replaces the editor.
      if (choice.target === 'eq') await keepUnsaved()
      await applyImport(choice, {
        saveEntry: library.save,
        loadEq: onLoadEntry,
        saveCorrection: onSaveHeadphoneProfile,
      })
    },
  }
}

export type EqEntry = ReturnType<typeof useEqEntry>
