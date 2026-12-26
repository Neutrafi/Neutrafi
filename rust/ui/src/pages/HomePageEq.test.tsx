import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { CorrectionProvider } from '@/hooks/useCorrection'
import { useEq } from '@/hooks/useEq'
import * as api from '@/lib/api'
import { defaultBand, defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { resetOnboarding } from '@/onboarding/onboardingStore'
import { FLAT_SUMMARY, homeProps } from '@/test/homeProps'
import { HomePage } from './HomePage'

/** Home over the real EQ hook and the mock backend. */
function Home({ start = false }: { start?: boolean }) {
  const eq = useEq()
  const none = { summary: FLAT_SUMMARY, profiles: [FLAT_SUMMARY], targetPreset: 'flat' as const }
  const flat = { bassDb: 0, tiltDb: 0, trebleDb: 0, earGainDb: 0 }
  return (
    <AppearanceProvider>
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <HomePage {...homeProps({ eq, ...(start && { ...none, targetValues: flat }) })} />
        <output data-testid="eq-of">{eq.snapshot.output}</output>
      </CorrectionProvider>
    </AppearanceProvider>
  )
}

/** An edit before the EQ is read would be replaced by it. */
const eqRead = () => waitFor(() => expect(screen.getByTestId('eq-of')).not.toBeEmptyDOMElement())
const half = () => screen.getByTestId('home-eq')
const fader = (name: string) => within(half()).getByRole('slider', { name: `${name} gain` })

describe('the EQ on Home', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOnboarding()
  })

  it('makes an EQ with the first move, and saves it', async () => {
    const user = userEvent.setup()
    render(<Home />)
    await eqRead()
    expect(screen.getByRole('button', { name: 'EQ: Flat' })).toBeInTheDocument()
    expect(within(half()).queryByRole('button', { name: 'Save' })).toBeNull()

    fireEvent.keyDown(fader('1k Hz'), { key: 'ArrowUp' })
    expect(await screen.findByRole('button', { name: 'EQ: Untitled EQ' })).toBeInTheDocument()
    expect(screen.getByTestId('home-gain-5')).toHaveTextContent('+0.1')
    expect(half()).toHaveTextContent('not saved')

    await user.click(within(half()).getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(within(half()).queryByRole('button', { name: 'Save' })).toBeNull())
    expect(within(half()).getByRole('button', { name: 'Open EQ' })).toHaveFocus()
    expect((await api.eqLibraryList()).entries).toHaveLength(1)
    expect(half()).not.toHaveTextContent('not saved')
  })

  it('loads a saved EQ from the menu and says which bands the faders do not show', async () => {
    const user = userEvent.setup()
    const eq = defaultSettings()
    eq.parametric.bands = [{ ...defaultBand(), frequencyHz: 3000, gainDb: 3 }]
    await api.eqLibrarySave({ name: 'Vocal clarity', kind: 'my', eq })
    render(<Home />)
    await user.click(await screen.findByRole('button', { name: 'EQ: Flat' }))
    await user.click(await screen.findByRole('menuitemradio', { name: 'Vocal clarity' }))
    expect(await screen.findByRole('button', { name: 'EQ: Vocal clarity' })).toBeInTheDocument()
    expect(half()).toHaveTextContent('1 parametric band also plays')
    expect(
      screen.getByRole('heading', { level: 2, name: 'Living room + Vocal clarity' }),
    ).toBeVisible()
  })

  it('blocks the faders while the EQ could not be loaded', async () => {
    const refresh = vi.fn()
    const props = homeProps()
    render(
      <AppearanceProvider>
        <CorrectionProvider enabled onEnabledChange={() => {}}>
          <HomePage {...props} eq={{ ...props.eq, loadError: 'backend unavailable', refresh }} />
        </CorrectionProvider>
      </AppearanceProvider>,
    )
    expect(within(half()).getByRole('alert')).toHaveTextContent('backend unavailable')
    expect(within(half()).queryByRole('slider')).toBeNull()
    await userEvent.click(within(half()).getByRole('button', { name: 'Retry' }))
    expect(refresh).toHaveBeenCalledTimes(1)
  })
})

describe('the first start of Home', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOnboarding({ wizardDone: true })
  })

  it('offers both ways in, and stays away once dismissed', async () => {
    const user = userEvent.setup()
    render(<Home start />)
    const start = await screen.findByTestId('home-start')
    expect(within(start).getByRole('heading', { level: 2 })).toHaveTextContent(
      'Where do you want to start?',
    )
    expect(within(start).getByRole('button', { name: 'Measure' })).toBeEnabled()
    expect(within(start).getByRole('button', { name: 'Open EQ' })).toBeEnabled()
    await user.click(within(start).getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByTestId('home-start')).toBeNull()
    expect(half()).toBeInTheDocument()
  })

  it('imports an EQ and then shows the sound', async () => {
    const user = userEvent.setup()
    render(<Home start />)
    await user.click(await screen.findByRole('button', { name: 'Import an EQ' }))
    const sheet = within(screen.getByRole('dialog'))
    await user.click(sheet.getByRole('button', { name: /Paste/ }))
    await user.click(sheet.getByRole('textbox'))
    await user.paste('Preamp: -3 dB\nFilter 1: ON PK Fc 1000 Hz Gain 3 dB Q 1')
    await user.click(sheet.getByRole('button', { name: /Preview|Read|Next/ }))
    await user.click(await sheet.findByRole('button', { name: /^Import/ }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(screen.queryByTestId('home-start')).toBeNull()
    expect(half()).toHaveTextContent('1 parametric band also plays')
  })

  it('waits for the wizard, and goes once there is an EQ', async () => {
    resetOnboarding()
    const { unmount } = render(<Home start />)
    await screen.findByRole('button', { name: 'EQ: Flat' })
    expect(screen.queryByTestId('home-start')).toBeNull()
    unmount()

    resetOnboarding({ wizardDone: true })
    await api.eqLibrarySave({ name: 'Vocal clarity', kind: 'my', eq: defaultSettings() })
    render(<Home start />)
    await screen.findByRole('button', { name: 'EQ: Flat' })
    await waitFor(() => expect(half()).toBeInTheDocument())
    expect(screen.queryByTestId('home-start')).toBeNull()
  })
})
