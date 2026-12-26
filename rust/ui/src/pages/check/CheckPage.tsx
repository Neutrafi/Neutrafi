import { useEffect, useRef, useState } from 'react'
import { subscribe } from '@/lib/api'
import { useCheck } from '@/hooks/useCheck'
import { CheckOverview } from '@/pages/check/CheckOverview'
import { ComparePage } from '@/pages/check/ComparePage'
import { TranslationCheck } from '@/pages/check/TranslationCheck'

type CheckView = 'overview' | 'translation' | 'compare'

/** Check section router. Views are local because checks are temporary. */
export function CheckPage() {
  const [view, setView] = useState<CheckView>('overview')
  const { clear } = useCheck()

  // Every Check override ends when its screen closes or the tab is left.
  useEffect(() => () => void clear(), [clear, view])

  // The button that opened a view goes with the old one, so its heading takes the focus.
  const pageRef = useRef<HTMLDivElement>(null)
  const shownRef = useRef(view)
  useEffect(() => {
    if (shownRef.current === view) return
    shownRef.current = view
    pageRef.current?.querySelector('h1')?.focus()
  }, [view])

  // The desktop ends the override when the window closes or the output
  // changes; return to the overview so no screen claims a check still plays.
  useEffect(() => {
    let disposed = false
    let off: (() => void) | undefined
    subscribe('check://ended', () => setView('overview')).then(
      (unlisten) => (disposed ? unlisten() : (off = unlisten)),
      () => {
        // Browser preview and the mock backend have no Tauri event bridge.
      },
    )
    return () => {
      disposed = true
      off?.()
    }
  }, [])

  return (
    <div ref={pageRef} className="contents">
      {view === 'translation' && <TranslationCheck onExit={() => setView('overview')} />}
      {view === 'compare' && <ComparePage onBack={() => setView('overview')} />}
      {view === 'overview' && (
        <CheckOverview
          onTranslation={() => setView('translation')}
          onCompare={() => setView('compare')}
        />
      )}
    </div>
  )
}
