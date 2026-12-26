import { act, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { patchMockSync, setMockSync } from '@/lib/mock'
import { openWizard } from '@/onboarding/onboardingStore'
import { holdSteps, openApp, resetSync } from '@/test/sync'

beforeEach(resetSync)
afterEach(resetSync)

const notice = () => screen.findByTestId('sync-notice')
const noNotice = () =>
  waitFor(() => expect(screen.queryByTestId('sync-notice')).not.toBeInTheDocument())
const tab = (name: string) => screen.findByRole('tab', { name })

describe('a computer that asks to be let in', () => {
  it('shows on every page, and is let in only by the button for it', async () => {
    const { user, commands } = openApp('join-request')
    for (const page of ['Home', 'Emulation', 'Outputs', 'Settings']) {
      await user.click(await tab(page))
      expect(await notice()).toHaveTextContent('asks to be let in')
    }
    await user.click(screen.getByRole('button', { name: 'Look…' }))
    const dialog = await screen.findByRole('dialog', { name: 'Let Kitchen Mac in?' })
    expect(within(dialog).getByTestId('sync-number')).toHaveTextContent('482 913')
    expect(await within(dialog).findByText('The number here is 4 8 2, 9 1 3.')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Same number, let it in' }))
    expect(commands.calls('sync_request_answer')).toEqual([{ id: 'join-1', same: true }])
    expect(await screen.findByText(/Kitchen Mac comes in/)).toBeInTheDocument()
  })

  it('Enter, Escape and a click beside it never say yes', async () => {
    const { user, commands } = openApp('join-compare')
    const dialog = await screen.findByRole('dialog', { name: 'Let Kitchen Mac in?' })
    expect(within(dialog).getByRole('button', { name: 'No' })).toHaveFocus()
    await user.keyboard('{Enter}')
    await waitFor(() => expect(dialog).not.toBeInTheDocument())
    act(() => setMockSync('join-compare'))
    const again = await screen.findByRole('dialog', { name: 'Let Kitchen Mac in?' })
    await user.click(again.parentElement?.firstElementChild as Element)
    expect(commands.calls('sync_request_answer')).toHaveLength(1)
    await user.keyboard('{Escape}')
    await waitFor(() => expect(commands.calls('sync_request_answer')).toHaveLength(2))
    expect(commands.calls('sync_request_answer')).toEqual([
      { id: 'join-1', same: false },
      { id: 'join-1', same: false },
    ])
  })

  it('takes one answer while the app works', async () => {
    const { user, commands } = openApp('join-compare')
    const release = commands.hold('sync_request_answer')
    const yes = await screen.findByRole('button', { name: 'Same number, let it in' })
    await user.click(yes)
    await user.click(yes)
    await user.click(screen.getByRole('button', { name: 'No' }))
    expect(yes).toHaveAttribute('aria-disabled', 'true')
    expect(commands.calls('sync_request_answer')).toEqual([{ id: 'join-1', same: true }])
    release()
  })

  it('a failed answer keeps the question open with its sentence', async () => {
    const { user, commands } = openApp('join-compare')
    commands.fail('sync_request_answer', 'The request is over.')
    await user.click(await screen.findByRole('button', { name: 'Same number, let it in' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('The request is over.')
    await user.click(screen.getByRole('button', { name: 'No' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
  })

  it('says when the other computer has stopped', async () => {
    openApp('join-compare')
    await screen.findByRole('dialog', { name: 'Let Kitchen Mac in?' })
    act(() => patchMockSync({ joinRequests: [] }))
    expect(await screen.findByText('Kitchen Mac does not ask any more.')).toBeInTheDocument()
  })

  it('Not mine signs that computer out', async () => {
    const { user, commands } = openApp('join-request')
    await user.click(await screen.findByRole('button', { name: 'Not mine' }))
    const dialog = await screen.findByRole('dialog', { name: 'Not your computer?' })
    expect(dialog).toHaveTextContent('Change your password')
    await user.click(screen.getByRole('button', { name: 'Sign it out' }))
    expect(commands.calls('sync_sign_out_computer')).toEqual([{ id: 'new' }])
    await noNotice()
  })
})

describe('questions', () => {
  it('opens by itself with Keep in focus', async () => {
    const { user, commands } = openApp('deleted-in-use')
    const dialog = await screen.findByRole('dialog', { name: 'Keep Studio room here?' })
    expect(dialog).toHaveTextContent('It was deleted on Studio PC. Main Output plays with it')
    expect(screen.getByRole('button', { name: 'Keep' })).toHaveFocus()
    await user.click(screen.getByRole('button', { name: 'Delete here too' }))
    expect(commands.calls('sync_answer')).toEqual([{ id: 'question-1', answer: 'delete' }])
  })

  it('closing it decides nothing and leaves a notice on Home', async () => {
    const { user, commands } = openApp('large-deletion')
    await screen.findByRole('dialog', { name: 'Delete 23 things from this computer?' })
    await user.keyboard('{Escape}')
    expect(commands.calls('sync_answer')).toEqual([])
    expect(await notice()).toHaveTextContent('Nothing goes until you choose')
    await user.click(screen.getByRole('button', { name: 'Choose…' }))
    await user.click(await screen.findByRole('button', { name: 'Keep them' }))
    expect(commands.calls('sync_answer')).toEqual([{ id: 'question-1', answer: 'keep' }])
  })

  it('waits until setup is over', async () => {
    act(() => openWizard())
    const { user } = openApp('deleted-in-use')
    await screen.findByTestId('onboarding-wizard')
    expect(screen.queryByRole('dialog', { name: /Keep/ })).not.toBeInTheDocument()
    await user.click(screen.getByTestId('wizard-skip'))
    expect(
      await screen.findByRole('dialog', { name: 'Keep Studio room here?' }),
    ).toBeInTheDocument()
  })
})

describe('notices on Home', () => {
  it('shows one after the other, the most urgent first', async () => {
    const { user, commands } = openApp('many')
    act(() => patchMockSync({ joinRequests: [] }))
    expect(await notice()).toHaveTextContent('Storage is full')
    expect(await notice()).toHaveTextContent('3 more after this.')
    await user.click(screen.getByRole('button', { name: 'Close this notice' }))
    expect(await notice()).toHaveTextContent('You hear the new version now.')
    await user.click(screen.getByRole('button', { name: 'Go back to the old one' }))
    expect(commands.calls('sync_go_back')).toEqual([{ id: 'changed-playing' }])
    await waitFor(() =>
      expect(screen.getByTestId('sync-notice')).toHaveTextContent('Both are kept'),
    )
    await user.click(screen.getByRole('button', { name: 'OK' }))
    expect(commands.calls('sync_close_notice')).toEqual([{ id: 'kept-both' }])
    await waitFor(() =>
      expect(screen.getByTestId('sync-notice')).toHaveTextContent('Studio PC has'),
    )
  })

  it('has no way back when there is no old version', async () => {
    openApp('changed-playing')
    await screen.findByRole('button', { name: 'Go back to the old one' })
    act(() =>
      patchMockSync({
        notices: [
          {
            id: 'n',
            kind: 'changed_while_playing',
            name: 'Studio room',
            changedBy: 'Studio PC',
            canGoBack: false,
          },
        ],
      }),
    )
    await waitFor(() =>
      expect(
        screen.queryByRole('button', { name: 'Go back to the old one' }),
      ).not.toBeInTheDocument(),
    )
  })

  it('a closed status stays closed, until sync worked in between', async () => {
    const { user } = openApp('signed-out')
    await user.click(await screen.findByRole('button', { name: 'Close this notice' }))
    await noNotice()
    await user.click(await tab('Emulation'))
    await user.click(await tab('Home'))
    await noNotice()
    act(() => setMockSync('on'))
    act(() => setMockSync('signed-out'))
    expect(await notice()).toHaveTextContent('Sign in again')
  })

  it('signs in again without asking for the address', async () => {
    const { user, commands } = openApp('signed-out')
    const endStep = holdSteps()
    await user.click(await screen.findByRole('button', { name: 'Sign in…' }))
    expect(commands.calls('sync_sign_in')).toEqual([{ address: 'https://sync.mira.home' }])
    await screen.findByRole('dialog', { name: 'Finish in your browser' })
    endStep()
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    await noNotice()
    expect(screen.queryByText('Save your recovery key')).not.toBeInTheDocument()
  })

  it('offers a sound for a new output, for this output only', async () => {
    const { user, commands } = openApp('output-offer')
    await user.click(await screen.findByRole('button', { name: 'Choose…' }))
    await screen.findByRole('dialog', { name: 'Which sound for which output?' })
    expect(screen.queryByLabelText('Sound for Main Output')).not.toBeInTheDocument()
    const use = screen.getByRole('button', { name: 'Use these' })
    expect(use).toBeDisabled()
    await user.selectOptions(screen.getByLabelText('Sound for MacBook Pro Speakers'), 'offer-2')
    await user.click(use)
    expect(commands.calls('sync_take_output_sounds')).toEqual([
      { take: [{ outputId: 'out-builtin', offerId: 'offer-2' }] },
    ])
    await noNotice()
  })

  it('shows the sentence of a command that fails, and the button works again', async () => {
    const { user, commands } = openApp('kept-both')
    commands.fail('sync_close_notice', 'The folder is read-only.')
    await user.click(await screen.findByRole('button', { name: 'OK' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('The folder is read-only.')
    await user.click(screen.getByRole('button', { name: 'OK' }))
    await noNotice()
  })

  it('says nothing while everything works', async () => {
    openApp('on')
    await tab('Home')
    await waitFor(() => expect(screen.getByRole('heading', { name: 'Home' })).toBeInTheDocument())
    await noNotice()
  })
})
