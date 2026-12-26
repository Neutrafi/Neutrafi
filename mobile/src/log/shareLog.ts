/**
 * Share the phone event log as a plain `.txt` through the system share sheet.
 * The copy goes to the cache folder, which the system may clear at any time.
 */
import { File, Paths } from 'expo-file-system'
import * as Sharing from 'expo-sharing'

import { readEventLog } from './eventLog'

const SHARE_FILE_NAME = 'neutrafi-phone-log.txt'

/** Resolves with the sentence to show when nothing could be shared, else null. */
export async function shareEventLog(): Promise<string | null> {
  try {
    return await share()
  } catch (error) {
    return error instanceof Error ? error.message : 'The log could not be shared.'
  }
}

async function share(): Promise<string | null> {
  const text = await readEventLog()
  if (!text) return 'The phone log is empty.'
  if (!(await Sharing.isAvailableAsync())) {
    throw new Error('Sharing is not available on this phone.')
  }
  const file = new File(Paths.cache, SHARE_FILE_NAME)
  if (file.exists) file.delete()
  file.create()
  await file.write(text)
  await Sharing.shareAsync(file.uri, {
    mimeType: 'text/plain',
    UTI: 'public.plain-text',
    dialogTitle: 'Share Neutrafi phone log',
  })
  return null
}
