import { useEffect, useId, useState, type KeyboardEvent, type ReactNode } from 'react'
import { Check, ChevronRight, CircleAlert, Search } from 'lucide-react'
import {
  DOWNLOADING_TEXT,
  ExternalLink,
  headphoneName,
  OpraLogo,
  SEARCH_DOWNLOAD_TEXT,
} from '@/components/OnlineCredits'
import { Button } from '@/components/ui/button'
import { eqOnlinePrepare, eqOnlineSearch, type OnlineHit } from '@/lib/eqOnlineApi'
import { cn, messageOf } from '@/lib/utils'
import type { OnlineHeadphones } from './useOnlineHeadphones'

/** How long after the last key a search starts. */
const PAUSE_MS = 50

function Alert({ children }: { children: ReactNode }) {
  return (
    <p role="alert" className="nf-note" data-tone="danger">
      <CircleAlert aria-hidden="true" />
      {children}
    </p>
  )
}

/**
 * The search field of the headphone side, or what turning search on does.
 * `children` shows while nothing is typed.
 */
export function HeadphoneSearch({
  online,
  chosenId,
  onChoose,
  children,
}: {
  online: OnlineHeadphones
  chosenId: string | null
  onChoose: (hit: OnlineHit) => void
  children: ReactNode
}) {
  const listId = useId()
  const [query, setQuery] = useState('')
  const [found, setFound] = useState<{ query: string; hits: OnlineHit[] } | null>(null)
  const [active, setActive] = useState(-1)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [preparing, setPreparing] = useState(true)
  const { source, enabled, refresh } = online
  const sourceId = source?.id
  const counted = source?.headphones ?? null
  const text = query.trim()

  useEffect(() => {
    if (!sourceId || !enabled) return
    let cancelled = false
    eqOnlinePrepare(sourceId)
      .then(
        () => {
          if (!cancelled) refresh()
        },
        () => {
          // The first search tries again, and says what is wrong.
        },
      )
      .finally(() => {
        if (!cancelled) setPreparing(false)
      })
    return () => {
      cancelled = true
    }
  }, [sourceId, enabled, refresh])

  useEffect(() => {
    if (!text || !sourceId || !enabled) return
    let cancelled = false
    const wait = window.setTimeout(() => {
      eqOnlineSearch(sourceId, text).then(
        (hits) => {
          if (cancelled) return
          setFound({ query: text, hits })
          setActive(-1)
          setError(null)
          // The first search downloads the list, so its size is known now.
          if (counted === null) refresh()
        },
        (e: unknown) => {
          if (cancelled) return
          setFound(null)
          setError(messageOf(e))
        },
      )
    }, PAUSE_MS)
    return () => {
      cancelled = true
      window.clearTimeout(wait)
    }
  }, [text, sourceId, enabled, counted, refresh])

  if (!enabled || !source) {
    return (
      <>
        {enabled === false && source ? (
          <div className="flex flex-col items-start gap-3">
            <p className="text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
              {SEARCH_DOWNLOAD_TEXT}
            </p>
            <Button
              disabled={busy}
              onClick={() => {
                setBusy(true)
                void online.turnOn().finally(() => setBusy(false))
              }}
            >
              Turn on search
            </Button>
          </div>
        ) : (
          !online.error && (
            <p role="status" className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
              Checking online search…
            </p>
          )
        )}
        {online.error && <Alert>{online.error}</Alert>}
        {children}
      </>
    )
  }

  const downloading =
    counted === null && !error && (preparing || (text !== '' && found?.query !== text))
  // While the next answer is on its way, the last one stays.
  const hits = text && found ? found.hits : []
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      if (hits.length === 0) return
      const step = event.key === 'ArrowDown' ? 1 : -1
      const next = active < 0 && step < 0 ? hits.length - 1 : active + step
      setActive((next + hits.length) % hits.length)
    } else if (event.key === 'Enter' && hits[active]) {
      event.preventDefault()
      onChoose(hits[active])
    } else if (event.key === 'Escape') {
      setQuery('')
      setActive(-1)
    }
  }
  const optionId = (index: number) => `${listId}-${index}`

  return (
    <>
      {/* The whole field shows the focus ring, not the bare input inside it. */}
      <div className="nf-field flex h-11 shrink-0 items-center gap-2.5 px-4 outline-offset-2 has-[input:focus-visible]:[outline:var(--nf-focus-width)_solid_var(--accent-focus)]">
        <Search
          className="h-4 w-4 shrink-0 text-[var(--nf-color-text-tertiary)]"
          aria-hidden="true"
        />
        <input
          role="combobox"
          aria-label="Search headphones"
          aria-expanded={hits.length > 0}
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={active >= 0 ? optionId(active) : undefined}
          autoComplete="off"
          spellCheck={false}
          placeholder={
            counted === null
              ? 'Search headphones'
              : `Search ${counted.toLocaleString('en-US')} headphones`
          }
          value={query}
          onChange={(event) => {
            setQuery(event.target.value)
            setActive(-1)
            if (!event.target.value.trim()) setError(null)
          }}
          onKeyDown={onKeyDown}
          className="h-full min-w-0 flex-1 bg-transparent text-[13px] !outline-none"
        />
      </div>
      <div className="flex items-center gap-3 px-1 text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
        <OpraLogo className="h-4" />
        <p>
          <ExternalLink url={source.homepage} onError={(e) => setError(messageOf(e))}>
            {source.name}
          </ExternalLink>
          : an open directory of headphones and corrections.
        </p>
      </div>
      {downloading && (
        <p role="status" className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
          {DOWNLOADING_TEXT}
        </p>
      )}
      {error && <Alert>{error}</Alert>}
      {online.error && <Alert>{online.error}</Alert>}
      {text && found && found.query === text && found.hits.length === 0 && (
        <p role="status" className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
          No headphones match “{text}”.
        </p>
      )}
      <ul
        id={listId}
        role="listbox"
        aria-label="Headphones"
        className={cn('max-h-[264px] overflow-y-auto', hits.length === 0 && 'hidden')}
      >
        {hits.map((hit, index) => (
          <li
            key={hit.id}
            id={optionId(index)}
            role="option"
            aria-selected={index === active}
            ref={index === active ? (item) => item?.scrollIntoView?.({ block: 'nearest' }) : null}
            onClick={() => onChoose(hit)}
            className={cn(
              'flex cursor-pointer items-center gap-3 rounded-control px-3 py-1.5 hover:bg-[var(--nf-ink-tint)]',
              (index === active || hit.id === chosenId) && 'bg-[var(--nf-ink-tint)]',
              index === active && 'outline outline-2 outline-[var(--accent-focus)]',
            )}
          >
            <span className="min-w-0 flex-1">
              <span className="block truncate text-[13px] font-medium" title={headphoneName(hit)}>
                {headphoneName(hit)}
              </span>
              <span className="block text-[11.5px] text-[var(--nf-color-text-secondary)]">
                {hit.corrections} {hit.corrections === 1 ? 'correction' : 'corrections'}
              </span>
            </span>
            {hit.id === chosenId ? (
              <>
                <Check className="h-4 w-4 shrink-0" aria-hidden="true" />
                <span className="sr-only">Chosen</span>
              </>
            ) : (
              <ChevronRight className="h-4 w-4 shrink-0" aria-hidden="true" />
            )}
          </li>
        ))}
      </ul>
      {!text && children}
    </>
  )
}
