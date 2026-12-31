import { act, createEvent, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { patchMockSync } from '@/lib/mock'
import { openWizard, resetOnboarding } from '@/onboarding/onboardingStore'
import { openApp, openSyncSettings, resetSync } from '@/test/sync'

beforeEach(() => {
  resetSync()
  resetOnboarding()
})
afterEach(resetSync)

const ZIP = new Uint8Array([0x50, 0x4b, 3, 4])

function dropped(name: string, bytes = ZIP): File {
  const file = new File([bytes], name)
  // jsdom has no File.arrayBuffer.
  Object.defineProperty(file, 'arrayBuffer', { value: async () => bytes.buffer })
  return file
}

function drop(target: Element, file: File): Event {
  const event = createEvent.drop(target, { dataTransfer: { files: [file], items: [] } })
  fireEvent(target, event)
  return event
}

describe('restoring a backup', () => {
  it('shows what is in the file, restores the ticked part and says what came in', async () => {
    const { user, commands } = await openSyncSettings('off')
    await user.click(await screen.findByRole('button', { name: 'Restore…' }))
    const dialog = await screen.findByRole('dialog', { name: 'Restore from a backup file' })
    expect(dialog).toHaveTextContent('4 profiles, 6 EQs, 1 microphone file, the sound of 3 outputs')
    await user.click(within(dialog).getByRole('checkbox', { name: 'App settings' }))
    await user.click(within(dialog).getByRole('button', { name: 'Restore' }))
    const done = await screen.findByRole('dialog', { name: 'Restored' })
    expect(done).toHaveTextContent('4 profiles, 6 EQs and 1 microphone file came in.')
    expect(done).not.toHaveTextContent('app settings came in')
    expect(commands.calls('backup_restore')).toEqual([{ yourSound: true, appSettings: false }])
  })

  it('offers the sounds of the outputs in the file', async () => {
    const { user } = await openSyncSettings('on')
    await user.click(await screen.findByRole('button', { name: 'Restore…' }))
    await user.click(await screen.findByRole('button', { name: 'Restore' }))
    await user.click(await screen.findByRole('button', { name: 'Choose for outputs…' }))
    expect(
      await screen.findByRole('dialog', { name: 'Which sound for which output?' }),
    ).toBeInTheDocument()
  })

  it('names what stayed out, and still offers the sounds of the outputs', async () => {
    const { user, commands } = await openSyncSettings('on')
    const problems = ['“Bass” is not valid.', 'And 2 more.']
    commands.answer('backup_restore', { profiles: 1, eqs: 0, microphones: 0, problems })
    await user.click(await screen.findByRole('button', { name: 'Restore…' }))
    await user.click(await screen.findByRole('button', { name: 'Restore' }))
    const done = await screen.findByRole('dialog', { name: 'Restored, but not everything' })
    expect(done).toHaveTextContent('1 profile came in.')
    expect(within(done).getByRole('alert')).toHaveTextContent('“Bass” is not valid. And 2 more.')
    expect(within(done).getByRole('button', { name: 'Choose for outputs…' })).toBeInTheDocument()
  })

  it.each([
    ['backup.newer', /Update Neutrafi first/],
    ['backup.damaged', /damaged/],
    ['other', /From the app/],
  ])('%s says so and lets the person choose another file', async (code, text) => {
    const { user, commands } = await openSyncSettings('off')
    commands.fail('backup_open', 'From the app.', code)
    await user.click(await screen.findByRole('button', { name: 'Restore…' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(text)
    await user.click(screen.getByRole('button', { name: 'Choose another file…' }))
    expect(await screen.findByRole('button', { name: 'Restore' })).toBeInTheDocument()
  })

  it('a cancelled file dialog opens nothing', async () => {
    const { user, commands } = await openSyncSettings('off')
    commands.answer('backup_open', null)
    await user.click(await screen.findByRole('button', { name: 'Restore…' }))
    await waitFor(() => expect(commands.calls('backup_open')).toHaveLength(1))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('a failed restore keeps the page open to try again', async () => {
    const { user, commands } = await openSyncSettings('off')
    await user.click(await screen.findByRole('button', { name: 'Restore…' }))
    commands.fail('backup_restore', 'The disk is full.')
    await user.click(await screen.findByRole('button', { name: 'Restore' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('The disk is full.')
    await user.click(screen.getByRole('button', { name: 'Restore' }))
    expect(await screen.findByRole('dialog', { name: 'Restored' })).toBeInTheDocument()
  })
})

describe('a backup dropped on the window', () => {
  it('opens the restore page with the content of the file', async () => {
    const { commands } = openApp('off')
    const home = await screen.findByRole('tab', { name: 'Home' })
    const event = drop(home, dropped('Studio.neutrafi-backup'))
    expect(event.defaultPrevented).toBe(true)
    const dialog = await screen.findByRole('dialog', { name: 'Restore from a backup file' })
    expect(dialog).toHaveTextContent('Studio.neutrafi-backup')
    expect(commands.calls('backup_open_dropped')).toEqual([
      { fileName: 'Studio.neutrafi-backup', data: ZIP },
    ])
  })

  it('goes past the drop zone of the EQ page, which then takes no import', async () => {
    const { user } = openApp('off')
    await user.click(await screen.findByRole('tab', { name: 'EQ' }))
    drop(await screen.findByTestId('eq-workspace'), dropped('Studio.neutrafi-backup'))
    await screen.findByRole('dialog', { name: 'Restore from a backup file' })
    expect(screen.getAllByRole('dialog')).toHaveLength(1)
  })

  it('says when the file is something else in disguise', async () => {
    openApp('off')
    const home = await screen.findByRole('tab', { name: 'Home' })
    drop(home, dropped('note.neutrafi-backup', new Uint8Array([1, 2, 3])))
    expect(await screen.findByRole('alert')).toHaveTextContent('not a Neutrafi backup')
  })

  it('refuses a huge file before it reads it', async () => {
    const { commands } = openApp('off')
    const file = dropped('huge.neutrafi-backup')
    Object.defineProperty(file, 'size', { value: 16 * 1024 * 1024 + 1 })
    drop(await screen.findByRole('tab', { name: 'Home' }), file)
    expect(await screen.findByRole('alert')).toHaveTextContent('too large')
    expect(commands.calls('backup_open_dropped')).toEqual([])
  })

  it('leaves other files alone', async () => {
    const { commands } = openApp('off')
    drop(await screen.findByRole('tab', { name: 'Home' }), dropped('eq.txt'))
    expect(commands.calls('backup_open_dropped')).toEqual([])
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })
})

describe('first launch', () => {
  it('brings the sound from a file and does not ask how to correct it', async () => {
    act(() => openWizard())
    const { user } = openApp('off')
    const wizard = await screen.findByTestId('onboarding-wizard')
    expect(wizard).toHaveTextContent('Step 1 of 5')
    await user.click(within(wizard).getByRole('button', { name: 'Backup file…' }))
    await user.click(await screen.findByRole('button', { name: 'Restore' }))
    await user.click(await screen.findByRole('button', { name: 'Done' }))
    expect(within(wizard).getByText('Your sound is here')).toBeInTheDocument()
    expect(wizard).toHaveTextContent('Step 1 of 4')
    const next = () => user.click(screen.getByTestId('wizard-next'))
    await next()
    await next()
    await user.click(await screen.findByTestId('wizard-volume-later'))
    expect(await screen.findByTestId('wizard-step-finish')).toHaveTextContent(
      'Your profiles came along.',
    )
    expect(screen.getByTestId('wizard-finish')).toHaveTextContent('Done')
  })

  it('signs in and comes back to setup with the sound', async () => {
    act(() => openWizard())
    const { user } = openApp('first-contact')
    await user.click(await screen.findByRole('button', { name: 'Start sync' }))
    await screen.findByRole('dialog', { name: 'Which sound for which output?' })
    await user.keyboard('{Escape}')
    const wizard = screen.getByTestId('onboarding-wizard')
    expect(within(wizard).getByText('Your sound is here')).toBeInTheDocument()
  })

  it('claims only what is here when the server stops answering after the preview', async () => {
    act(() => openWizard())
    const { user, commands } = openApp('first-contact')
    const start = await screen.findByRole('button', { name: 'Start sync' })
    const answer = commands.hold('sync_first_contact')
    await user.click(start)
    const away = { kind: 'server_unreachable', syncedAtMs: null } as const
    act(() => patchMockSync({ phase: { kind: 'on', status: away } }))
    await act(async () => answer())
    const wizard = screen.getByTestId('onboarding-wizard')
    expect(within(wizard).getByText('Your sound is not here yet')).toBeInTheDocument()
    expect(wizard).toHaveTextContent(
      'Nothing came along yet. It comes when the server answers again.',
    )
    expect(wizard).toHaveTextContent('Step 1 of 5')
    const up = { kind: 'up_to_date', syncedAtMs: Date.now() } as const
    act(() => patchMockSync({ phase: { kind: 'on', status: up } }))
    expect(within(wizard).getByText('Your sound is here')).toBeInTheDocument()
    expect(wizard).toHaveTextContent('Step 1 of 4')
  })

  it('says which part came before the server stopped answering', async () => {
    act(() => openWizard())
    const { user, commands } = openApp('first-contact')
    const start = await screen.findByRole('button', { name: 'Start sync' })
    const answer = commands.hold('sync_first_contact')
    await user.click(start)
    const away = { kind: 'offline', waiting: 0, syncedAtMs: null } as const
    const here = { profiles: 3, eqs: 0, microphones: 0 }
    act(() => patchMockSync({ phase: { kind: 'on', status: away }, here }))
    await act(async () => answer())
    const wizard = screen.getByTestId('onboarding-wizard')
    expect(within(wizard).getByText('Part of your sound is here')).toBeInTheDocument()
    expect(wizard).toHaveTextContent(
      '2 profiles came along. The rest comes when the server answers again.',
    )
  })

  it('says that an empty account brought nothing, and still asks for the correction', async () => {
    act(() => openWizard())
    const { user } = openApp('off')
    const wizard = await screen.findByTestId('onboarding-wizard')
    await user.click(within(wizard).getByRole('button', { name: 'Sign in…' }))
    await user.type(await screen.findByLabelText('Address'), 'sync.mira.home{Enter}')
    await screen.findByText('Mira’s server')
    await user.keyboard('{Enter}')
    const key = await screen.findByRole('dialog', { name: 'Save your recovery key' })
    await user.click(within(key).getAllByRole('button', { name: 'Later' })[1])
    expect(within(wizard).getByText('Sync is on')).toBeInTheDocument()
    expect(wizard).toHaveTextContent('the account was empty')
    expect(wizard).toHaveTextContent('Step 1 of 5')
  })
})
