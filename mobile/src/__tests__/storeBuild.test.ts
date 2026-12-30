import { buildNumber } from '../../plugins/buildNumber'
import { withSigning } from '../../plugins/withReleaseSigning'

describe('the store build number', () => {
  test('follows the version, with room for more uploads of it', () => {
    expect(buildNumber('0.1.0', undefined)).toBe(10_000)
    expect(buildNumber('0.1.0', '')).toBe(10_000)
    expect(buildNumber('0.1.0', '2')).toBe(10_002)
    expect(buildNumber('1.2.3', '99')).toBe(1_020_399)
    expect(buildNumber('0.1.1', undefined)).toBeGreaterThan(buildNumber('0.1.0', '99'))
    expect(buildNumber('1.0.0', undefined)).toBeGreaterThan(buildNumber('0.99.99', '99'))
  })

  test('refuses what would not fit or order', () => {
    for (const version of ['1.0', '1.0.0-beta', '0.100.0', '0.0.100', '2100.0.0']) {
      expect(() => buildNumber(version, undefined)).toThrow('No build number')
    }
    for (const counter of ['100', '-1', '1.5', 'x']) {
      expect(() => buildNumber('0.1.0', counter)).toThrow('NEUTRAFI_BUILD')
    }
  })
})

describe('Android release signing', () => {
  const template = `
android {
    signingConfigs {
        debug {
            storeFile file('debug.keystore')
        }
    }
    buildTypes {
        debug {
            signingConfig signingConfigs.debug
        }
        release {
            // Caution! In production, you need to generate your own keystore file.
            // see https://reactnative.dev/docs/signed-apk-android.
            signingConfig signingConfigs.debug
        }
    }
}
`

  test('keeps the debug key out of release builds', () => {
    const gradle = withSigning(template)
    const release = gradle.slice(gradle.lastIndexOf('release {'))
    expect(release).not.toContain('signingConfigs.debug')
    expect(release).toContain("System.getenv('NEUTRAFI_KEYSTORE') ? signingConfigs.release : null")
    expect(gradle).toContain("required('NEUTRAFI_KEY_PASSWORD')")
    expect(gradle).toContain('${name} must be set')
    expect(gradle.match(/signingConfig signingConfigs\.debug/g)).toHaveLength(1)
  })

  test('fails when the template is not the expected one', () => {
    expect(() => withSigning('android {}')).toThrow('template changed')
  })
})
