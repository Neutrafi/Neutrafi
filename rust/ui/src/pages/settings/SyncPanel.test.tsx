import { act, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { patchMockSync } from '@/lib/mock'
import { mockSyncComputers } from '@/lib/mock/syncStates'
import { openSyncSettings, resetSync } from '@/test/sync'

beforeEach(resetSync)
afterEach(resetSync)

const button = (name: string) => screen.findByRole('button', { name })

describe('Settings › Sync, off', () => {
  it('has only the own server and the backup file', async () => {
    await openSyncSettings('off')
    const panel = await screen.findByTestId('settings-sync')
    expect(within(panel).getByRole('button', { name: 'Use your own server…' })).toBeInTheDocument()
    expect(panel).toHaveTextContent('The file is not encrypted')
    expect(panel).toHaveTextContent('Shortcuts, app lists and ducking only go')
    expect(panel).not.toHaveTextContent(/Google|Apple|Move to another/)
  })

  it('opens the guide, and shows its address when the browser does not open', async () => {
    const { user, commands } = await openSyncSettings('off')
    const guide = 'https://neutrafi.com/docs/guide/sync-server'
    vi.spyOn(window, 'open').mockReturnValue(null)
    await user.click(await button('Open the guide'))
    expect(commands.calls('host_open_url')).toEqual([{ url: guide }])
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    commands.fail('host_open_url', 'No browser.')
    await user.click(await button('Open the guide'))
    expect(await screen.findByRole('alert')).toHaveTextContent(guide)
  })

  it('says where the backup was saved, and nothing after a cancel', async () => {
    const { user, commands } = await openSyncSettings('off')
    await user.click(await button('Back up…'))
    expect(await screen.findByText(/^Saved to ~\/Documents/)).toBeInTheDocument()
    commands.answer('backup_save', null)
    await user.click(await button('Back up…'))
    await waitFor(() => expect(screen.queryByText(/^Saved to/)).not.toBeInTheDocument())
  })

  it('names the files that are not in the backup', async () => {
    const { user, commands } = await openSyncSettings('off')
    const missing = ['The file of “desk” is damaged, so the backup does not have it.']
    commands.answer('backup_save', { path: '/home/a.neutrafi-backup', missing })
    await user.click(await button('Back up…'))
    expect(await screen.findByRole('alert')).toHaveTextContent('“desk” is damaged')
    expect(screen.getByText('Saved to /home/a.neutrafi-backup')).toBeInTheDocument()
  })
})

describe('Settings › Sync, on', () => {
  it('starts with the status and follows it', async () => {
    const { user, commands } = await openSyncSettings('unreachable')
    const status = await screen.findByTestId('sync-status')
    expect(status).toHaveTextContent('Server does not answer')
    await user.click(await button('Try now'))
    expect(commands.calls('sync_now')).toHaveLength(1)
    await waitFor(() => expect(status).toHaveTextContent('Up to date'))
  })

  it('announces that it syncs, not each step', async () => {
    await openSyncSettings('syncing')
    const status = await screen.findByTestId('sync-status')
    const announced = within(status).getByRole('status')
    expect(announced).toHaveTextContent(/^Syncing…$/)
    act(() =>
      patchMockSync({ phase: { kind: 'on', status: { kind: 'syncing', done: 9, total: 12 } } }),
    )
    expect(status).toHaveTextContent('Syncing 9 of 12')
    expect(announced).toHaveTextContent(/^Syncing…$/)
  })

  it('turns your sound off at once, and the status turns it on again', async () => {
    const { user, commands } = await openSyncSettings('on')
    await user.click(await screen.findByRole('switch', { name: 'Sync your sound' }))
    await waitFor(() => expect(screen.getByTestId('sync-status')).toHaveTextContent('Paused'))
    await user.click(await button('Turn on'))
    expect(commands.calls('sync_set_kinds')).toEqual([
      { yourSound: false, appSettings: true },
      { yourSound: true, appSettings: true },
    ])
  })

  it('asks before it takes the app settings of the account', async () => {
    const { user, commands } = await openSyncSettings('settings-off')
    const settings = await screen.findByRole('switch', { name: 'Sync app settings' })
    await user.click(settings)
    await screen.findByRole('dialog', { name: 'Use the app settings of your account?' })
    await user.keyboard('{Enter}')
    expect(commands.calls('sync_set_kinds')).toEqual([])
    expect(settings).not.toBeChecked()
    expect(settings).toHaveFocus()
    await user.click(settings)
    await user.click(await button('Use them'))
    expect(commands.calls('sync_set_kinds')).toEqual([{ yourSound: true, appSettings: true }])
    await waitFor(() => expect(settings).toBeChecked())
  })

  it('signs out another computer, but not without asking', async () => {
    const { user, commands } = await openSyncSettings('on')
    await user.click(await button('Sign out Studio PC'))
    await screen.findByRole('dialog', { name: 'Sign out Studio PC?' })
    expect(commands.calls('sync_sign_out_computer')).toEqual([])
    await user.click(await button('Sign it out'))
    expect(commands.calls('sync_sign_out_computer')).toEqual([{ id: 'pc' }])
    await waitFor(() => expect(screen.queryByText('Studio PC')).not.toBeInTheDocument())
  })

  it('has no way to sign out others while this one is signed out', async () => {
    await openSyncSettings('signed-out')
    await screen.findByText('Studio PC')
    expect(screen.queryByRole('button', { name: 'Sign out Studio PC' })).not.toBeInTheDocument()
  })

  it('says before signing out what has not synced yet', async () => {
    const { user, commands } = await openSyncSettings('unsynced')
    await user.click(await button('Sign out'))
    const dialog = await screen.findByRole('dialog', { name: 'Sign out on this computer?' })
    expect(dialog).toHaveTextContent('2 changes have not been synced yet.')
    expect(dialog).not.toHaveTextContent('The server cannot hear of it now')
    commands.fail('sync_sign_out', 'Could not sign out.')
    await user.click(within(dialog).getByRole('button', { name: 'Sign out' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not sign out.')
    await user.click(within(dialog).getByRole('button', { name: 'Sign out' }))
    expect(await button('Use your own server…')).toBeInTheDocument()
  })

  it('says before signing out that the only key goes, and offers to save it first', async () => {
    const { user, commands } = await openSyncSettings('key-not-saved')
    await user.click(await button('Sign out'))
    let dialog = await screen.findByRole('dialog', { name: 'Sign out on this computer?' })
    expect(dialog).toHaveTextContent('You have not saved the recovery key')
    expect(dialog).toHaveTextContent(/can let this \w+ in again, as long as it is still signed in/)
    expect(dialog).not.toHaveTextContent('and in your account')
    await user.click(within(dialog).getByRole('button', { name: 'Show or save the key…' }))
    const key = await screen.findByRole('dialog', { name: 'Recovery key' })
    expect(commands.calls('sync_sign_out')).toEqual([])
    await user.click(await within(key).findByTestId('recovery-key'))
    await user.click(within(key).getByRole('button', { name: 'Done' }))
    await user.click(await button('Sign out'))
    dialog = await screen.findByRole('dialog', { name: 'Sign out on this computer?' })
    expect(dialog).toHaveTextContent('and in your account')
    expect(dialog).not.toHaveTextContent('recovery key')
  })

  it('says that nobody can open the account when no other computer has the key', async () => {
    const { user, commands } = await openSyncSettings('key-not-saved')
    await screen.findByTestId('sync-status')
    act(() => patchMockSync({ computers: [mockSyncComputers().here] }))
    await user.click(await button('Sign out'))
    const dialog = await screen.findByRole('dialog', { name: 'Sign out on this computer?' })
    expect(dialog).toHaveTextContent('nobody could open your account after that')
    await user.click(within(dialog).getByRole('button', { name: 'Sign out' }))
    expect(commands.calls('sync_sign_out')).toHaveLength(1)
  })

  it('does not warn about a key that opens nothing any more', async () => {
    const { user } = await openSyncSettings('key-changed')
    await screen.findByTestId('sync-status')
    act(() => patchMockSync({ recoveryKeySaved: false }))
    await user.click(await button('Sign out'))
    const dialog = await screen.findByRole('dialog', { name: 'Sign out on this computer?' })
    expect(dialog).not.toHaveTextContent('recovery key')
  })

  it('says that ducking syncs with the app settings', async () => {
    const { user } = await openSyncSettings('settings-off')
    const panel = await screen.findByTestId('settings-sync')
    expect(panel).toHaveTextContent('shortcuts, app lists and ducking.')
    await user.click(await screen.findByRole('switch', { name: 'Sync app settings' }))
    const dialog = await screen.findByRole('dialog', {
      name: 'Use the app settings of your account?',
    })
    expect(dialog).toHaveTextContent('Shortcuts, app lists and ducking change only')
  })

  it('says that a server that is away keeps this computer in its list', async () => {
    const { user } = await openSyncSettings('unreachable')
    await user.click(await button('Sign out'))
    const dialog = await screen.findByRole('dialog', { name: 'Sign out on this computer?' })
    expect(dialog).toHaveTextContent('The server cannot hear of it now')
  })

  it('shows what could not sync', async () => {
    const { user } = await openSyncSettings('failed-many')
    await user.click(await button('Show them'))
    const dialog = await screen.findByRole('dialog', { name: 'These could not sync' })
    expect(within(dialog).getAllByRole('listitem')).toHaveLength(3)
    expect(dialog).toHaveTextContent('Microphone file · It is damaged on this computer.')
  })

  it('opens the releases for the update', async () => {
    const { user, commands } = await openSyncSettings('update')
    await user.click(await button('Update…'))
    await waitFor(() => expect(commands.calls('host_open_url')).toHaveLength(1))
    expect(commands.calls('host_open_url')[0]?.url).toMatch(/\/releases$/)
  })

  it('brings a deleted profile back', async () => {
    const { user, commands } = await openSyncSettings('on')
    await user.click(await button('Recently deleted'))
    await user.click(await button('Restore Bass test'))
    expect(commands.calls('sync_restore_deleted')).toEqual([{ id: 'deleted-2' }])
    expect(await screen.findByText('Bass test is back on your computers.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Restore Bass test' })).not.toBeInTheDocument()
  })

  it('a list that cannot be read has a way on', async () => {
    const { user, commands } = await openSyncSettings('on')
    commands.fail('sync_deleted', 'The server does not answer.')
    await user.click(await button('Recently deleted'))
    expect(await screen.findByRole('alert')).toHaveTextContent('The server does not answer.')
    await user.click(await button('Try again'))
    expect(await button('Restore Bedroom')).toBeInTheDocument()
  })

  it('has the way to a new key, for a stolen computer', async () => {
    const { user, commands } = await openSyncSettings('on')
    await user.click(await button('Start with a new key…'))
    const dialog = await screen.findByRole('dialog', { name: 'Start with a new key?' })
    expect(dialog).toHaveTextContent('Sign the stolen computer out first.')
    await user.click(await button('Empty the account'))
    expect(commands.calls('sync_start_new')).toHaveLength(1)
    expect(
      await screen.findByRole('dialog', { name: 'Save your recovery key' }),
    ).toBeInTheDocument()
  })
})

describe('deleting the account', () => {
  const open = async () => {
    const app = await openSyncSettings('on')
    await app.user.click(await button('Delete account'))
    const dialog = await screen.findByRole('dialog', { name: 'Delete your sync account?' })
    return { ...app, dialog, red: within(dialog).getByRole('button', { name: 'Delete account' }) }
  }

  it('saves the ticked backup first', async () => {
    const { user, commands, red } = await open()
    const release = commands.hold('backup_save')
    await user.click(red)
    expect(commands.calls('backup_save')).toHaveLength(1)
    expect(commands.calls('sync_delete_account')).toEqual([])
    release()
    await waitFor(() => expect(commands.calls('sync_delete_account')).toHaveLength(1))
  })

  it.each(['cancelled', 'failed'])('deletes nothing when the backup is %s', async (how) => {
    const { user, commands, dialog, red } = await open()
    if (how === 'cancelled') commands.answer('backup_save', null)
    else commands.fail('backup_save', 'The disk is full.')
    await user.click(red)
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(
      how === 'cancelled' ? 'the account was not deleted' : 'The disk is full.',
    )
    expect(commands.calls('sync_delete_account')).toEqual([])
  })

  it('deletes nothing when the backup misses a file', async () => {
    const { user, commands, dialog, red } = await open()
    commands.answer('backup_save', { path: '/a', missing: ['The file of “desk” is damaged.'] })
    await user.click(red)
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(
      'The file of “desk” is damaged. The account was not deleted.',
    )
    expect(commands.calls('sync_delete_account')).toEqual([])
  })

  it('needs no backup when it is not ticked', async () => {
    const { user, commands, dialog, red } = await open()
    await user.click(within(dialog).getByRole('checkbox', { name: 'Save a backup file first' }))
    await user.click(red)
    await waitFor(() => expect(commands.calls('sync_delete_account')).toHaveLength(1))
    expect(commands.calls('backup_save')).toEqual([])
  })
})

it('a state that cannot be read shows why, and a way on', async () => {
  const { user } = await openSyncSettings('on', (commands) =>
    commands.fail('sync_state', 'The sync folder cannot be read.'),
  )
  expect(await screen.findByRole('alert')).toHaveTextContent('The sync folder cannot be read.')
  await user.click(await button('Try again'))
  expect(await screen.findByTestId('sync-status')).toHaveTextContent('Up to date')
})
