import { useEffect, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { licencesText } from '@/lib/hostApi'
import { messageOf } from './SettingsParts'

/** The line between two parts of the file that `rust/scripts/licences.py` writes. */
const RULE = /^(?=={20})/m

/** The licence texts of this build, read when the dialog opens. */
export function LicencesDialog({ onClose }: { onClose: () => void }) {
  const [parts, setParts] = useState<string[] | null>(null)
  const [message, setMessage] = useState('Loading…')

  useEffect(() => {
    licencesText()
      .then((text) => {
        if (text === null) {
          setMessage(
            'This copy of Neutrafi has no licence file. A release from the Neutrafi releases page includes it.',
          )
        } else setParts(text.split(RULE))
      })
      .catch((e: unknown) => setMessage(messageOf(e)))
  }, [])

  return (
    <AccessibleDialog title="Open source licences" onClose={onClose} widthClass="max-w-[760px]">
      {parts === null ? (
        <p role="status" className="text-[12px] text-[var(--nf-color-text-secondary)]">
          {message}
        </p>
      ) : (
        // Parts off screen are not laid out, so a file of a few MB stays fast.
        parts.map((part, index) => (
          <pre
            key={index}
            className="whitespace-pre-wrap break-words font-mono text-[11px] leading-4 [contain-intrinsic-size:auto_300px] [content-visibility:auto]"
          >
            {part}
          </pre>
        ))
      )}
    </AccessibleDialog>
  )
}
