/**
 * The one rule for the store build number: `android.versionCode` and `ios.buildNumber`.
 *
 * MAJOR * 1000000 + MINOR * 10000 + PATCH * 100 + counter, so 0.1.0 is 10000. A second upload
 * of one version needs a higher number: set NEUTRAFI_BUILD to 1, then 2, up to 99. The next
 * version starts above all of them.
 */
function buildNumber(version, counter) {
  const parts = /^(\d+)\.(\d+)\.(\d+)$/.exec(version)
  const [major, minor, patch] = parts ? parts.slice(1).map(Number) : []
  // Google Play takes no number above 2100000000.
  if (!parts || major > 2099 || minor > 99 || patch > 99) {
    throw new Error(`No build number for version ${version}: use MAJOR.MINOR.PATCH below 100.`)
  }
  const extra = counter === undefined || counter === '' ? 0 : Number(counter)
  if (!Number.isInteger(extra) || extra < 0 || extra > 99) {
    throw new Error(`NEUTRAFI_BUILD must be a whole number from 0 to 99, not "${counter}".`)
  }
  return major * 1_000_000 + minor * 10_000 + patch * 100 + extra
}

module.exports = { buildNumber }
