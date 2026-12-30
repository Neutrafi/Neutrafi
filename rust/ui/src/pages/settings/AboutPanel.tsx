import { useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import { LicencesDialog } from './LicencesDialog'
import { hostAppInfo, hostOpenUrl, isHostSimulated, type HostInfo } from '@/lib/hostApi'
import { Row, SettingsCard, SettingsPanel, messageOf } from './SettingsParts'

/** `GUIDE_URL` of the desktop, which opens only its own pages. */
const GUIDE_URL = 'https://neutrafi.com/docs/guide/'

export function AboutPanel() {
  const [info, setInfo] = useState<HostInfo | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [showLicences, setShowLicences] = useState(false)

  useEffect(() => {
    hostAppInfo()
      .then(setInfo)
      .catch((e: unknown) => setError(messageOf(e)))
  }, [])

  const open = async (url: string) => {
    setError(null)
    try {
      await hostOpenUrl(url)
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }

  return (
    <SettingsPanel id="about" title="About" intro="Neutrafi is free software.">
      <SettingsCard>
        <Row label="Version">
          <span data-testid="about-version">{info ? info.version : 'Loading…'}</span>
          {isHostSimulated() && ' (browser preview)'}
        </Row>
        <Row label="Licence">
          <span data-testid="about-licence">{info?.license ?? 'AGPL-3.0-only'}</span>
          {' · '}You may use, study, share and change it under the GNU Affero General Public
          Licence.
        </Row>
        <Row
          label="Help"
          action={
            <div className="flex flex-wrap gap-2">
              <Button size="sm" variant="secondary" onClick={() => void open(GUIDE_URL)}>
                Open the guide
              </Button>
              <Button
                size="sm"
                variant="secondary"
                onClick={() => info && void open(`${info.sourceUrl}/discussions`)}
                disabled={!info}
              >
                Ask a question
              </Button>
            </div>
          }
        >
          The guide explains every page. Questions go to Discussions on GitHub.
        </Row>
        <Row
          label="Source code"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => info && void open(info.sourceUrl)}
              disabled={!info}
            >
              Open source page
            </Button>
          }
        >
          {info?.sourceUrl ?? ''}
        </Row>
        {error && (
          <p role="alert" className="mt-2 text-[12px] text-[var(--nf-color-feedback-danger)]">
            {error}
          </p>
        )}
      </SettingsCard>

      <SettingsCard title="Third-party components">
        <Row
          label="Libraries"
          action={
            <Button size="sm" variant="secondary" onClick={() => setShowLicences(true)}>
              Open source licences
            </Button>
          }
        >
          Neutrafi is built with other people’s open source libraries and fonts.
        </Row>
      </SettingsCard>
      {showLicences && <LicencesDialog onClose={() => setShowLicences(false)} />}
    </SettingsPanel>
  )
}
