import lock from '../../package-lock.json'
import {
  androidLibraries,
  differences,
  npmLibraries,
  pack,
  unknownPods,
} from '../../scripts/licences'
import { libraries } from '../licences'
import npm from '../licences/npm.json'

describe('the licence list', () => {
  test('has every production package of the lock file, with a text', () => {
    // Out of date? Run: node scripts/licences.js npm
    const wanted = [{ name: 'Neutrafi Remote', version: '' }, ...npmLibraries(lock)]
    expect(differences(wanted, npm)).toEqual([])
  })

  test('starts with this app and shows each text', () => {
    const all = libraries()
    expect(all[0]?.name).toBe('Neutrafi Remote')
    expect(all.every((library) => library.texts.every((text) => text.length > 0))).toBe(true)
  })

  test('leaves development and host packages out', () => {
    const packages = {
      '': { version: '1.0.0' },
      'node_modules/a': { version: '1.0.0', license: 'MIT' },
      'node_modules/a/node_modules/@s/b': { version: '2.0.0', license: 'ISC' },
      'node_modules/dev': { version: '1.0.0', dev: true },
      'node_modules/host': { version: '1.0.0', os: ['darwin'] },
      'node_modules/local': { link: true },
    }
    expect(npmLibraries({ packages }).map((l) => `${l.name}@${l.version}`)).toEqual([
      '@s/b@2.0.0',
      'a@1.0.0',
    ])
  })

  test('reads the Gradle library list', () => {
    const list = 'com.google.zxing:core:3.5.4\tThe Apache License, Version 2.0\nx:y:1\t\n'
    expect(androidLibraries(list)).toMatchObject([
      {
        name: 'com.google.zxing:core',
        version: '3.5.4',
        licences: ['The Apache License, Version 2.0'],
      },
      { name: 'x:y', licences: [] },
    ])
  })

  test('notices a third-party pod that it does not know', () => {
    const lockfile = `PODS:
  - fmt (12.1.0)
  - Local (1.0.0)
  - "NewThing/Core (3.6.9)"
  - zstd (1.5.0)

EXTERNAL SOURCES:
  fmt:
    :path: build/rndeps-facades/fmt
  Local:
    :path: "../node_modules/local"
  zstd:
    :path: build/rndeps-facades/zstd

SPEC REPOS:
  trunk:
    - NewThing

SPEC CHECKSUMS:
  fmt: abc
`
    expect(unknownPods(lockfile)).toEqual([
      { name: 'NewThing', version: '3.6.9' },
      { name: 'zstd', version: '1.5.0' },
    ])
  })

  test('says what a data file lacks or has too much', () => {
    const data = JSON.parse(
      pack([{ name: 'a', version: '1', licence: 'MIT', texts: ['text\r\n'] }]),
    ) as typeof npm
    expect(differences([{ name: 'a', version: '1' }], data)).toEqual([])
    expect(differences([{ name: 'a', version: '2' }], data)).toEqual([
      'missing: a 2',
      'no longer there: a 1',
    ])
    expect(differences([{ name: 'a', version: '1' }], { ...data, texts: {} })).toEqual([
      'no text: a 1',
    ])
  })
})
