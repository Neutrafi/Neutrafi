import * as SecureStore from 'expo-secure-store'

import { HOST_KEY, PIN_KEY, TOKEN_KEY } from '../appStateTypes'
import { rememberPairing } from '../pairingStore'

jest.mock('expo-secure-store', () => ({
  WHEN_UNLOCKED_THIS_DEVICE_ONLY: 6,
  setItemAsync: jest.fn(async () => {}),
  deleteItemAsync: jest.fn(async () => {}),
}))

it('keeps the pairing on this phone, out of a backup for another one', async () => {
  await rememberPairing(
    {
      desktopName: 'Studio Mac',
      pairingToken: 'pairing-token-0123456789abcdef0123',
      sessionToken: 'session-token-0123456789abcdef0123',
    },
    { host: '192.168.1.20', port: 47800, fingerprint: `sha256:${'a'.repeat(64)}` },
  )
  const writes = (SecureStore.setItemAsync as jest.Mock).mock.calls
  expect(writes.map(([key]) => key)).toEqual(expect.arrayContaining([TOKEN_KEY, HOST_KEY, PIN_KEY]))
  for (const [, , options] of writes) {
    expect(options).toEqual({ keychainAccessible: SecureStore.WHEN_UNLOCKED_THIS_DEVICE_ONLY })
  }
})
