import { useEffect, useState, type ReactNode } from 'react'
import { X } from 'lucide-react'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { Button } from '@/components/ui/button'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useSync } from '@/hooks/useSync'
import { computerWord, listNames, statusView, syncNews, type SyncNews } from '@/lib/sync'
import {
  syncCloseNotice,
  syncGoBack,
  syncJoinAsk,
  syncOutputOffers,
  syncRequestLook,
  syncSignIn,
  type SyncState,
} from '@/lib/syncApi'
import { readPref, writePref } from '@/lib/uiPrefs'
import { navigateTo } from '@/onboarding/navigation'
import { Name, Problem, useAction, WaitButton } from './SyncParts'
import { askAgain, openSyncDialog, useSyncUi } from './syncUi'

/** The status that was closed on Home. It shows again after sync worked in between. */
const CLOSED_KEY = 'neutrafi.syncStatusClosed.v1'

/** One line above the page: what sync asks or has done, the most urgent first. */
export function SyncNotices({ home }: { home: boolean }) {
  const { state } = useSync()
  const { postponed } = useSyncUi()
  const [closed, setClosed] = useState(() => readPref<string | null>(CLOSED_KEY, null))
  const phase = state?.phase
  const works =
    phase?.kind === 'off' || (phase?.kind === 'on' && phase.status.kind === 'up_to_date')
  if (works && closed !== null) setClosed(null)
  useEffect(() => writePref(CLOSED_KEY, closed), [closed])

  const news = (state ? syncNews(state, home, closed) : []).filter(
    // A question that is not put off is open as a dialog.
    (entry) => entry.kind !== 'question' || postponed.includes(entry.id),
  )
  // The region is always there, else a screen reader misses what comes into it.
  return (
    <div role="status">
      {state && news.length > 0 && (
        <div className="mx-5 mt-3" data-testid="sync-notice">
          <NewsLine
            key={news[0].id}
            news={news[0]}
            more={news.length - 1}
            state={state}
            onCloseStatus={setClosed}
          />
        </div>
      )}
    </div>
  )
}

function NewsLine({
  news,
  more,
  state,
  onCloseStatus,
}: {
  news: SyncNews
  more: number
  state: SyncState
  onCloseStatus: (status: string) => void
}) {
  const word = computerWord(useHostPermissions()?.platform)
  const { busy, error, setError, run } = useAction()
  const button = (label: string, work: () => Promise<unknown>, main = false) => (
    <WaitButton
      size="sm"
      variant={main ? 'default' : 'secondary'}
      waiting={busy}
      onClick={() => void run(work)}
    >
      {label}
    </WaitButton>
  )

  let title: string | undefined
  let text: ReactNode
  let actions: ReactNode
  let tone: 'info' | 'warning' = 'info'
  let onClose: (() => void) | undefined

  if (news.kind === 'join') {
    text = 'Another computer signed in to your sync account and asks to be let in.'
    actions = (
      <>
        {button('Look…', () => syncRequestLook(news.id), true)}
        <Button
          size="sm"
          variant="secondary"
          onClick={() => openSyncDialog({ kind: 'not_mine', computerId: news.request.computerId })}
        >
          Not mine
        </Button>
      </>
    )
  } else if (news.kind === 'question') {
    const { question } = news
    text =
      question.kind === 'deleted_in_use' ? (
        <>
          <Name>{question.name}</Name> was deleted on <Name>{question.deletedBy}</Name>, and you use
          it here{question.outputs.length > 0 && ` with ${listNames(question.outputs)}`}. It stays
          until you choose.
        </>
      ) : (
        `Sync waits: ${question.count} things were deleted at once. Nothing goes until you choose.`
      )
    actions = (
      <Button size="sm" variant="secondary" onClick={() => askAgain(question.id)}>
        Choose…
      </Button>
    )
  } else if (news.kind === 'status') {
    const view = statusView(state, word)
    title = view?.title
    text = view?.text
    tone = 'warning'
    onClose = () => onCloseStatus(news.id)
    actions =
      news.id === 'signed_out' ? (
        button('Sign in…', () => syncSignIn(state.account?.address ?? ''))
      ) : news.id === 'key_changed' ? (
        button(`Let this ${word} in…`, syncJoinAsk)
      ) : (
        <Button size="sm" variant="secondary" onClick={() => navigateTo('settings', 'sync')}>
          Open Sync
        </Button>
      )
  } else {
    const { notice } = news
    const close = () => syncCloseNotice(notice.id)
    if (notice.kind === 'kept_both') {
      text = (
        <>
          <Name>{notice.name}</Name> changed on two computers. Both are kept: “
          <Name>{notice.name}</Name>” and “<Name>{notice.copyName}</Name>”.
        </>
      )
      actions = button('OK', close)
    } else if (notice.kind === 'changed_while_playing') {
      text = (
        <>
          <Name>{notice.name}</Name> was changed on <Name>{notice.changedBy}</Name>. You hear the
          new version now.
        </>
      )
      actions = (
        <>
          {notice.canGoBack && button('Go back to the old one', () => syncGoBack(notice.id))}
          {button('OK', close)}
        </>
      )
    } else {
      text = (
        <>
          <Name>{notice.outputName}</Name> is here for the first time. <Name>{notice.from}</Name>{' '}
          has a sound for it.
        </>
      )
      const choose = async () => {
        const offers = (await syncOutputOffers()).filter(
          (offer) => offer.outputName === notice.outputName,
        )
        if (offers.length === 0) throw new Error('This output is not connected now.')
        openSyncDialog({ kind: 'outputs', offers, noticeId: notice.id })
      }
      actions = (
        <>
          {button('Choose…', choose)}
          {button('Leave as it is', close)}
        </>
      )
    }
  }

  return (
    <div className="relative">
      <PlatformNote title={title} tone={tone} actions={actions} className={onClose && 'pr-12'}>
        {text}
        {more > 0 && (
          <span className="text-[var(--nf-color-text-tertiary)]"> {more} more after this.</span>
        )}
      </PlatformNote>
      {onClose && (
        <Button
          variant="ghost"
          size="icon-sm"
          className="absolute right-2 top-2 rounded-full"
          aria-label="Close this notice"
          onClick={() => {
            setError(null)
            onClose()
          }}
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
        </Button>
      )}
      <Problem>{error}</Problem>
    </div>
  )
}
