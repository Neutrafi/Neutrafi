import type { ReactNode } from 'react'
import opraLogo from '@/assets/opra-logo.png'
import { eqOnlineOpenLink, type OnlineAttribution, type OnlineHit } from '@/lib/eqOnlineApi'
import { hostOpenUrl } from '@/lib/hostApi'
import { cn } from '@/lib/utils'

/** What turning search on downloads, from where, and what stays here. */
export const SEARCH_DOWNLOAD_TEXT =
  "Search downloads OPRA's list (about 1.6 MB) from opra.roonlabs.net. What you type stays on this computer."

/** Shown while the first download runs. */
export const DOWNLOADING_TEXT = 'Downloading the headphone list…'

export function headphoneName(hit: Pick<OnlineHit, 'vendor' | 'model'>): string {
  return [hit.vendor, hit.model].filter(Boolean).join(' ')
}

/** The OPRA logo in the text colour: black in light mode, white in dark mode. */
export function OpraLogo({ className }: { className?: string }) {
  const mask = `url("${opraLogo}") center / contain no-repeat`
  return (
    <span
      role="img"
      aria-label="OPRA"
      className={cn('inline-block h-5 shrink-0 text-[var(--nf-color-text-primary)]', className)}
      style={{ aspectRatio: '1590 / 628', backgroundColor: 'currentColor', mask }}
    />
  )
}

/** The window does not follow links itself; the system browser opens them. */
export function ExternalLink({
  url,
  open,
  onError,
  children,
}: {
  url: string
  /** In place of opening `url`. */
  open?: () => Promise<void>
  onError: (error: unknown) => void
  children: ReactNode
}) {
  return (
    <a
      href={url}
      className="underline"
      onClick={(event) => {
        event.preventDefault()
        void (open ? open() : hostOpenUrl(url)).catch(onError)
      }}
    >
      {children}
    </a>
  )
}

/**
 * Who made a correction and who hands it out. The author is linked only with the
 * id of the correction: the app looks the address up itself.
 */
export function OnlineCredits({
  credit,
  correctionId,
  onError,
}: {
  credit: OnlineAttribution
  correctionId?: string
  onError: (error: unknown) => void
}) {
  return (
    <div className="min-w-0">
      <p className="text-[13px] font-semibold">
        Preset created by{' '}
        {credit.link && correctionId ? (
          <ExternalLink
            url={credit.link}
            open={() => eqOnlineOpenLink(correctionId)}
            onError={onError}
          >
            {credit.author}
          </ExternalLink>
        ) : (
          credit.author
        )}
      </p>
      <p className="mt-0.5 text-[11.5px] text-[var(--nf-color-text-tertiary)]">
        Distributed by{' '}
        <ExternalLink url={credit.sourceUrl} onError={onError}>
          {credit.sourceName}
        </ExternalLink>
        {' · '}
        <ExternalLink url={credit.licenceUrl} onError={onError}>
          {credit.licenceName}
        </ExternalLink>
      </p>
    </div>
  )
}
