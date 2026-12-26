import { screen, waitFor, within } from '@testing-library/react'
import type { UserEvent } from '@testing-library/user-event'
import { act } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { MOCK_RECOVERY_KEY, setMockSync, setMockSyncWait } from '@/lib/mock'
import { holdSteps, openApp, openSyncSettings, resetSync } from '@/test/sync'

beforeEach(resetSync)
afterEach(resetSync)

const dialog = (name: string) => screen.findByRole('dialog', { name })
const press = async (user: UserEvent, name: string) =>
  user.click(await screen.findByRole('button', { name }))

async function signIn(user: UserEvent, address = 'sync.mira.home') {
  await press(user, 'Use your own server…')
  await user.type(await screen.findByLabelText('Address'), `${address}{Enter}`)
  await screen.findByText('Mira’s server')
  await user.keyboard('{Enter}')
}

describe('the first computer', () => {
  it('checks the address, waits for the browser and offers the key', async () => {
    const { user, commands } = await openSyncSettings('off')
    const endStep = holdSteps()
    await signIn(user)
    expect(commands.calls('sync_check_server')).toEqual([{ address: 'sync.mira.home' }])
    expect(commands.calls('sync_sign_in')).toEqual([{ address: 'https://sync.mira.home' }])
    expect(await dialog('Finish in your browser')).toBeInTheDocument()
    endStep()
    expect(await dialog('Save your recovery key')).toBeInTheDocument()
  })

  it.each([
    ['offline.mira.home', /No answer from offline\.mira\.home/],
    ['certificate.mira.home', /certificate is not trusted/],
    ['website.mira.home', /no Neutrafi sync server/],
    ['old.mira.home', /version 0\.9/],
    ['http://sync.mira.home', /not a server address/],
  ])('says what is wrong with %s, and the next address works', async (address, problem) => {
    const { user, commands } = await openSyncSettings('off')
    await press(user, 'Use your own server…')
    const field = await screen.findByLabelText('Address')
    await user.type(field, `${address}{Enter}`)
    expect(await screen.findByRole('alert')).toHaveTextContent(problem)
    expect(commands.calls('sync_sign_in')).toEqual([])
    await user.clear(field)
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    await user.type(field, 'sync.mira.home{Enter}')
    expect(await screen.findByText('Mira’s server')).toBeInTheDocument()
  })

  it('a changed address must be checked again before the browser opens', async () => {
    const { user, commands } = await openSyncSettings('off')
    await press(user, 'Use your own server…')
    const field = await screen.findByLabelText('Address')
    await user.type(field, 'sync.mira.home{Enter}')
    await screen.findByRole('button', { name: 'Sign in' })
    await user.type(field, '.example')
    expect(screen.queryByRole('button', { name: 'Sign in' })).not.toBeInTheDocument()
    expect(commands.calls('sync_sign_in')).toEqual([])
  })

  it('Cancel ends the wait for the browser and leaves sync off', async () => {
    const { user, commands } = await openSyncSettings('browser')
    await dialog('Finish in your browser')
    await press(user, 'Cancel')
    expect(await screen.findByText('Sync through your own server')).toBeInTheDocument()
    expect(commands.calls('sync_cancel_sign_in')).toHaveLength(1)
  })

  it.each([
    ['browser-timed-out', /too long/],
    ['browser-refused', /did not sign in/],
    ['browser-failed', /did not finish/],
  ] as const)('%s says so and can start again', async (state, text) => {
    const { user, commands } = openApp(state)
    expect(await dialog('You are not signed in')).toHaveTextContent(text)
    await press(user, 'Try again')
    expect(commands.calls('sync_sign_in')).toEqual([{ address: 'https://sync.mira.home' }])
  })

  it('a button that waits works once', async () => {
    const { user, commands } = await openSyncSettings('off')
    await press(user, 'Use your own server…')
    await user.type(await screen.findByLabelText('Address'), 'sync.mira.home')
    const release = commands.hold('sync_check_server')
    await press(user, 'Check')
    const waiting = screen.getByRole('button', { name: 'Checking…' })
    expect(waiting).toHaveAttribute('aria-disabled', 'true')
    expect(waiting).toHaveFocus()
    await user.click(waiting)
    await user.keyboard('{Enter}')
    expect(commands.calls('sync_check_server')).toHaveLength(1)
    release()
  })
})

describe('the recovery key', () => {
  /** Everywhere the page could leave the key: its text, its attributes and the storage. */
  const leaks = () => {
    const page = document.documentElement.outerHTML + JSON.stringify({ ...window.localStorage })
    const plain = page.toUpperCase().replaceAll(/[\s,-]/g, '')
    return plain.includes(MOCK_RECOVERY_KEY.replaceAll('-', ''))
  }

  it('is not on the page before the person asks, and gone after', async () => {
    const log = (['log', 'info', 'warn', 'error', 'debug'] as const).map((level) =>
      vi.spyOn(console, level),
    )
    const { user, commands } = await openSyncSettings('off')
    await signIn(user)
    await dialog('Save your recovery key')
    expect(commands.calls('sync_recovery_key')).toEqual([])
    expect(leaks()).toBe(false)

    await press(user, 'Show the key')
    expect(await screen.findByTestId('recovery-key')).toHaveTextContent('K7QM 2XPD 9R4T HW3E')
    expect(leaks()).toBe(true)
    await press(user, 'Done')
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(leaks()).toBe(false)
    expect(JSON.stringify(log.map((spy) => spy.mock.calls))).not.toContain('K7QM')
  })

  it('is spelled for a screen reader', async () => {
    const { user } = await openSyncSettings('key-not-saved')
    await press(user, 'Show recovery key')
    expect(await screen.findByText(/^Recovery key: K 7 Q M, 2 X P D/)).toBeInTheDocument()
  })

  it('Later leaves the reminder in Settings, copying takes it away', async () => {
    const { user, commands } = await openSyncSettings('key-not-saved')
    const write = vi.spyOn(navigator.clipboard, 'writeText')
    await press(user, 'Show recovery key')
    await screen.findByTestId('recovery-key')
    await user.click(screen.getAllByRole('button', { name: 'Later' })[1])
    expect(commands.calls('sync_recovery_key_saved')).toEqual([])
    expect(screen.getByText('You have not saved it yet.')).toBeInTheDocument()

    await press(user, 'Show recovery key')
    await press(user, 'Copy')
    expect(await screen.findByText(/^Copied/)).toBeInTheDocument()
    expect(write).toHaveBeenCalledWith(MOCK_RECOVERY_KEY)
    expect(screen.queryByText('You have not saved it yet.')).not.toBeInTheDocument()
  })

  it('a copy that fails says what to do and does not count as saved', async () => {
    const { user, commands } = await openSyncSettings('key-not-saved')
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('no'))
    await press(user, 'Show recovery key')
    await press(user, 'Copy')
    expect(await screen.findByRole('alert')).toHaveTextContent(/copy it by hand/)
    expect(commands.calls('sync_recovery_key_saved')).toEqual([])
  })

  it('a cancelled file is not a saved key', async () => {
    const { user, commands } = await openSyncSettings('key-not-saved')
    await press(user, 'Show recovery key')
    commands.answer('sync_save_recovery_key', false)
    await press(user, 'Save to a file…')
    expect(screen.queryByText(/^Saved/)).not.toBeInTheDocument()
  })
})

describe('the second computer', () => {
  it('is let in after the same number, and brings the sound', async () => {
    const { user, commands } = await openSyncSettings('second')
    const endStep = holdSteps()
    await signIn(user)
    await dialog('Finish in your browser')
    endStep()
    const wait = await dialog('Let this Mac in')
    expect(within(wait).getByText('Waiting for the other computer')).toBeInTheDocument()
    await waitFor(() => expect(commands.calls('sync_join_ask')).toHaveLength(1))
    endStep()

    const same = await dialog('Is it the same number?')
    expect(within(same).getByTestId('sync-number')).toHaveTextContent('482 913')
    expect(await within(same).findByText('The number here is 4 8 2, 9 1 3.')).toHaveAttribute(
      'role',
      'status',
    )
    await press(user, 'It is the same')
    expect(commands.calls('sync_join_answer')).toEqual([{ same: true }])
    await dialog('Answer on the other computer too')
    endStep()

    const bring = await dialog('Bring your sound to this Mac')
    expect(bring).toHaveTextContent('4 profiles')
    expect(
      within(bring).getByRole('radio', { name: /Keep the settings of this Mac/ }),
    ).toBeChecked()
    await press(user, 'Start sync')
    expect(commands.calls('sync_first_contact')).toEqual([{ appSettings: false }])

    await dialog('Which sound for which output?')
    expect(screen.getByLabelText('Sound for Main Output')).toHaveDisplayValue(
      'Sound of Main Output on Studio PC',
    )
    expect(screen.getByLabelText('Sound for MacBook Pro Speakers')).toHaveDisplayValue(
      'Leave as it is',
    )
    await press(user, 'Use these')
    expect(commands.calls('sync_take_output_sounds')).toEqual([
      { take: [{ outputId: 'out-main', offerId: 'offer-1' }] },
    ])
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    // The key is safe on the first computer.
    expect(screen.queryByText('Save your recovery key')).not.toBeInTheDocument()
  })

  it('takes the settings of the account only when the person chooses them', async () => {
    const { user, commands } = openApp('first-contact')
    await user.click(await screen.findByRole('radio', { name: 'Use the settings from Studio PC' }))
    await press(user, 'Start sync')
    expect(commands.calls('sync_first_contact')).toEqual([{ appSettings: true }])
  })

  it('a click beside the number is no answer', async () => {
    const { user, commands } = openApp('compare')
    const same = await dialog('Is it the same number?')
    await user.click(same.parentElement?.firstElementChild as Element)
    expect(same).toBeInTheDocument()
    expect(commands.calls('sync_join_answer')).toEqual([])
  })

  it('Enter on its way to something else does not say yes', async () => {
    const { user, commands } = openApp('compare')
    await dialog('Is it the same number?')
    await user.keyboard('{Enter}')
    expect(commands.calls('sync_join_answer')).toEqual([{ same: false }])
    expect(await screen.findByRole('alert')).toHaveTextContent(/Nothing was handed over/)
  })

  it.each([
    ['ended-timed-out', /Nobody answered/],
    ['ended-refused', /said no/],
    ['ended-not-same', /another network/],
  ] as const)('%s says why and asks again', async (state, text) => {
    const { user, commands } = openApp(state)
    expect(await screen.findByRole('alert')).toHaveTextContent(text)
    expect(commands.calls('sync_join_ask')).toEqual([])
    await press(user, 'Try again')
    expect(await dialog('Is it the same number?')).toBeInTheDocument()
  })

  it('a request that cannot be sent shows its sentence and a way on', async () => {
    const { user, commands } = await openSyncSettings('second')
    commands.fail('sync_join_ask', 'The server does not answer.')
    await signIn(user)
    expect(await screen.findByRole('alert')).toHaveTextContent('The server does not answer.')
    await press(user, 'Try again')
    expect(await dialog('Is it the same number?')).toBeInTheDocument()
  })

  it('unlocks with the recovery key, and says what is wrong with another one', async () => {
    const { user, commands } = openApp('locked')
    await press(user, 'Use the recovery key…')
    const field = await screen.findByRole('textbox', { name: 'Recovery key' })
    await user.type(field, MOCK_RECOVERY_KEY.slice(0, -1))
    expect(screen.getByText('One character is missing.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Unlock' })).toBeDisabled()
    await user.keyboard('{Enter}')
    expect(commands.calls('sync_use_recovery_key')).toEqual([])

    await user.clear(field)
    await user.type(field, `${'A'.repeat(28)}{Enter}`)
    expect(await screen.findByRole('alert')).toHaveTextContent('belongs to another account')
    await user.clear(field)
    await user.type(field, `${'B'.repeat(28)}{Enter}`)
    expect(await screen.findByRole('alert')).toHaveTextContent('not a recovery key')
    await user.clear(field)
    await user.type(field, `${MOCK_RECOVERY_KEY.toLowerCase()}{Enter}`)
    expect(await dialog('Bring your sound to this Mac')).toBeInTheDocument()
  })

  it('a number that comes while the key is typed takes over', async () => {
    const { user } = openApp('locked')
    await press(user, 'Use the recovery key…')
    await dialog('Enter your recovery key')
    act(() => setMockSync('compare'))
    expect(await dialog('Is it the same number?')).toBeInTheDocument()
  })

  it('starts anew only on the red button, and shows the new key then', async () => {
    const { user, commands } = openApp('locked')
    await press(user, 'I have neither…')
    await dialog('Start with an empty account?')
    await user.keyboard('{Enter}')
    expect(await dialog('Let this Mac in')).toBeInTheDocument()
    expect(commands.calls('sync_start_new')).toEqual([])
    await press(user, 'I have neither…')
    await press(user, 'Empty the account')
    expect(await dialog('Save your recovery key')).toBeInTheDocument()
    expect(commands.calls('sync_start_new')).toHaveLength(1)
  })

  it('can be closed and gone on with in Settings, or signed out', async () => {
    const { user, commands } = await openSyncSettings('locked')
    setMockSyncWait(60_000)
    await dialog('Let this Mac in')
    await press(user, 'Close and go on later')
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(screen.getByText('This Mac is not let in yet')).toBeInTheDocument()
    await press(user, 'Go on…')
    await dialog('Let this Mac in')
    await press(user, 'Cancel and sign out')
    expect(await screen.findByText('Sync through your own server')).toBeInTheDocument()
    expect(commands.calls('sync_sign_out')).toHaveLength(1)
  })
})
