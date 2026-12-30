/**
 * Android release signing from the environment. `android/` is generated, so this edits the
 * template's app/build.gradle: a release build is signed with the key that NEUTRAFI_KEYSTORE
 * names, and is unsigned without it. It is never signed with the debug key.
 */
const { withAppBuildGradle } = require('expo/config-plugins')

const SIGNING = `signingConfigs {
        release {
            def keystore = System.getenv('NEUTRAFI_KEYSTORE')
            if (keystore) {
                def required = { name ->
                    def value = System.getenv(name)
                    if (!value) {
                        throw new GradleException("NEUTRAFI_KEYSTORE is set, so \${name} must be set too.")
                    }
                    return value
                }
                storeFile file(keystore)
                storePassword required('NEUTRAFI_KEYSTORE_PASSWORD')
                keyAlias required('NEUTRAFI_KEY_ALIAS')
                keyPassword required('NEUTRAFI_KEY_PASSWORD')
            }
        }`

/** The template's build.gradle with release signing. Throws when the template has changed. */
function withSigning(gradle) {
  const release = /(\n\s*release \{(?:\n\s*\/\/.*)*\n\s*)signingConfig signingConfigs\.debug\n/
  if (!gradle.includes('signingConfigs {') || !release.test(gradle)) {
    throw new Error('The Android template changed: update plugins/withReleaseSigning.js.')
  }
  return gradle
    .replace(
      release,
      "$1signingConfig System.getenv('NEUTRAFI_KEYSTORE') ? signingConfigs.release : null\n",
    )
    .replace('signingConfigs {', () => SIGNING)
}

module.exports = (config) =>
  withAppBuildGradle(config, (mod) => {
    mod.modResults.contents = withSigning(mod.modResults.contents)
    return mod
  })
module.exports.withSigning = withSigning
