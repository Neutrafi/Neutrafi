/** app.json plus what a store build derives from it. */
const { buildNumber } = require('./plugins/buildNumber')

module.exports = ({ config }) => {
  // Tools such as knip load this file without app.json.
  if (!config.version) return config
  const number = buildNumber(config.version, process.env.NEUTRAFI_BUILD)
  return {
    ...config,
    ios: { ...config.ios, buildNumber: String(number) },
    android: { ...config.android, versionCode: number },
  }
}
