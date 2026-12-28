import { useEffect, useId, useState, type FormEvent } from 'react'
import { CircleAlert } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
  DOWNLOADING_TEXT,
  ExternalLink,
  headphoneName,
  OpraLogo,
  SEARCH_DOWNLOAD_TEXT,
} from '@/components/OnlineCredits'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { getConfig, setConfigSection } from '@/lib/configApi'
import {
  eqOnlineCorrections,
  eqOnlinePrepare,
  eqOnlineSearch,
  eqOnlineSources,
  type OnlineAttribution,
  type OnlineCorrection,
  type OnlineHit,
  type OnlineSource,
} from '@/lib/eqOnlineApi'
import { messageOf } from '@/lib/utils'
import type { EqImport } from '@/types'

interface OnlineSearchProps {
  /** Shows the chosen correction in the import sheet's preview; changes nothing else. */
  onChoose: (name: string, preview: EqImport, online: OnlineAttribution) => void
}

function sentence(error: unknown): string {
  const message = messageOf(error)
  return message.charAt(0).toUpperCase() + message.slice(1)
}

/** "Search online" part of the Import EQ sheet. Searches OPRA by Roon. */
export function OnlineSearch({ onChoose }: OnlineSearchProps) {
  const fieldId = useId()
  const [source, setSource] = useState<OnlineSource | null>(null)
  const [enabled, setEnabled] = useState(false)
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<OnlineHit[] | null>(null)
  const [selectedHit, setSelectedHit] = useState<OnlineHit | null>(null)
  const [corrections, setCorrections] = useState<OnlineCorrection[] | null>(null)
  const [selected, setSelected] = useState<OnlineCorrection | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')

  useEffect(() => {
    let cancelled = false
    Promise.all([eqOnlineSources(), getConfig()]).then(
      ([list, snapshot]) => {
        if (cancelled) return
        setSource(list[0] ?? null)
        setEnabled(snapshot.config.eq.online_search)
      },
      (e: unknown) => {
        if (!cancelled) setError(sentence(e))
      },
    )
    return () => {
      cancelled = true
    }
  }, [])

  const sourceId = source?.id
  useEffect(() => {
    if (!sourceId || !enabled) return
    eqOnlinePrepare(sourceId).catch(() => {
      // The first search tries again, and says what is wrong.
    })
  }, [sourceId, enabled])

  if (source === null) {
    return error ? (
      <p role="alert" className="nf-note mt-4" data-tone="danger">
        <CircleAlert aria-hidden="true" />
        {error}
      </p>
    ) : (
      <p role="status" className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
        Checking online search…
      </p>
    )
  }

  const heading = (
    <h3 className="text-[14px] font-semibold" id={`${fieldId}-heading`}>
      Search online
    </h3>
  )

  const enable = async (checked: boolean) => {
    if (!checked) return
    setBusy(true)
    setError('')
    try {
      const snapshot = await setConfigSection('eq', { online_search: true })
      setEnabled(snapshot.config.eq.online_search)
    } catch (e: unknown) {
      setError(sentence(e))
    } finally {
      setBusy(false)
    }
  }

  if (!enabled) {
    return (
      <section aria-labelledby={`${fieldId}-heading`} className="flex flex-col gap-2">
        {heading}
        <p className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
          {SEARCH_DOWNLOAD_TEXT}
        </p>
        <label className="flex w-fit items-center gap-2 text-[12.5px]">
          <Switch
            aria-label="Online headphone search"
            checked={false}
            disabled={busy}
            onCheckedChange={(checked) => void enable(checked)}
            data-testid="online-search-inline-switch"
          />
          <span>Online headphone search</span>
        </label>
        {error && (
          <p role="alert" className="nf-note" data-tone="danger">
            <CircleAlert aria-hidden="true" />
            {error}
          </p>
        )}
      </section>
    )
  }

  const search = async (event: FormEvent) => {
    event.preventDefault()
    const text = query.trim()
    if (!text) return
    setBusy(true)
    setError('')
    setSelectedHit(null)
    setCorrections(null)
    setSelected(null)
    try {
      setHits(await eqOnlineSearch(source.id, text))
    } catch (e: unknown) {
      setHits(null)
      setError(sentence(e))
    } finally {
      setBusy(false)
    }
  }

  const pickHit = async (hit: OnlineHit) => {
    setSelectedHit(hit)
    setCorrections(null)
    setSelected(null)
    setError('')
    setBusy(true)
    try {
      setCorrections(await eqOnlineCorrections(source.id, hit.id))
    } catch (e: unknown) {
      setError(sentence(e))
    } finally {
      setBusy(false)
    }
  }

  const choose = () => {
    if (!selected || !selectedHit) return
    onChoose(`${headphoneName(selectedHit)}.txt`, selected.preview, {
      author: selected.author,
      details: selected.details,
      link: selected.link,
      sourceName: source.name,
      sourceUrl: source.homepage,
      licenceName: source.licenceName,
      licenceUrl: source.licenceUrl,
    })
  }

  return (
    <section aria-labelledby={`${fieldId}-heading`} className="flex flex-col gap-2.5">
      {heading}
      <form role="search" onSubmit={(event) => void search(event)} className="flex gap-2">
        <Input
          id={`${fieldId}-query`}
          aria-label="Headphone name"
          placeholder="Headphone name"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          className="flex-1"
        />
        <Button type="submit" variant="secondary" disabled={busy || !query.trim()}>
          Search
        </Button>
      </form>

      {busy && hits === null && source.headphones === null && (
        <p role="status" className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
          {DOWNLOADING_TEXT}
        </p>
      )}
      {error && (
        <p role="alert" className="nf-note" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          {error}
        </p>
      )}

      {hits && hits.length === 0 && (
        <p role="status" className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
          No headphones match “{query.trim()}”.
        </p>
      )}

      {hits && hits.length > 0 && (
        <ul
          aria-label="Search results"
          className="flex max-h-[180px] flex-col gap-1 overflow-y-auto"
        >
          {hits.map((hit) => (
            <li key={hit.id}>
              <button
                type="button"
                aria-pressed={selectedHit?.id === hit.id}
                disabled={busy}
                onClick={() => void pickHit(hit)}
                className="w-full rounded-control px-3 py-1.5 text-left text-[12.5px] hover:bg-[var(--nf-ink-tint)] aria-pressed:bg-[var(--nf-ink-tint)] aria-pressed:font-semibold"
              >
                {headphoneName(hit)}
              </button>
            </li>
          ))}
        </ul>
      )}

      {hits !== null && (
        <div className="flex items-center gap-3 text-[11.5px] text-[var(--nf-color-text-tertiary)]">
          <OpraLogo />
          <p>
            <ExternalLink url={source.homepage} onError={(e) => setError(sentence(e))}>
              {source.name}
            </ExternalLink>
            {'. '}
            {source.description}{' '}
            <ExternalLink url={source.licenceUrl} onError={(e) => setError(sentence(e))}>
              {source.licenceName}
            </ExternalLink>
            .
          </p>
        </div>
      )}

      {corrections && (
        <ul aria-label="Corrections" className="flex max-h-[220px] flex-col gap-1 overflow-y-auto">
          {corrections.map((item, index) => (
            <li key={item.id}>
              <button
                type="button"
                aria-pressed={selected?.id === item.id}
                onClick={() => setSelected(item)}
                className="flex w-full flex-col gap-0.5 rounded-control px-3 py-1.5 text-left text-[12.5px] hover:bg-[var(--nf-ink-tint)] aria-pressed:bg-[var(--nf-ink-tint)]"
              >
                <span className="flex items-center gap-2">
                  <strong className="font-semibold">{item.author}</strong>
                  {index === 0 && (
                    <span className="text-[11px] font-medium text-[var(--nf-color-text-secondary)]">
                      Suggested
                    </span>
                  )}
                </span>
                <span className="text-[11.5px] text-[var(--nf-color-text-secondary)]">
                  {item.details}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}

      {corrections && (
        <div className="flex items-center gap-3">
          <Button onClick={choose} disabled={!selected}>
            Preview
          </Button>
          {!selected && (
            <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">
              Select a correction first.
            </p>
          )}
        </div>
      )}
    </section>
  )
}
