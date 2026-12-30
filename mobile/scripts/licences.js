#!/usr/bin/env node
/**
 * The licences of everything in the release builds, with their texts, for the Licences sheet.
 *
 *   node scripts/licences.js npm                    production packages of package-lock.json
 *   node scripts/licences.js android <libraries.txt> Maven libraries; the list comes from
 *                                                   scripts/licences.gradle
 *   node scripts/licences.js ios <ios/Podfile.lock> libraries inside the pods, after `pod install`
 *
 * With `--check` in front, nothing is written: the run fails when the data file does not list
 * exactly what the input has. Writing needs the installed packages or the Gradle cache,
 * because the texts come from there; the rest of them are in scripts/licence-texts/.
 */
const { execFileSync } = require('node:child_process')
const crypto = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')

const ROOT = path.join(__dirname, '..')
const DATA = path.join(ROOT, 'src', 'licences')
const TEXTS = path.join(__dirname, 'licence-texts')

const read = (...parts) => fs.readFileSync(path.join(...parts), 'utf8')
const byName = (a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version)
const unique = (libraries) =>
  [...new Map(libraries.map((l) => [`${l.name}@${l.version}`, l])).values()].sort(byName)

/**
 * Libraries that are inside the prebuilt React Native, Hermes, CameraX and expo-camera
 * binaries. No package list names them. `tag` is the entry in React Native's
 * libs.versions.toml (Android), `pod` the one in Podfile.lock (iOS).
 */
const COMPILED_IN = [
  { name: 'Folly', tag: 'folly', pod: 'RCT-Folly', licence: 'Apache-2.0', file: 'folly' },
  { name: 'glog', tag: 'glog', pod: 'glog', licence: 'BSD-3-Clause', file: 'glog' },
  {
    name: 'double-conversion',
    tag: 'doubleconversion',
    pod: 'DoubleConversion',
    licence: 'BSD-3-Clause',
    file: 'double-conversion',
  },
  { name: 'Boost', tag: 'boost', pod: 'boost', licence: 'BSL-1.0', file: 'boost' },
  { name: '{fmt}', tag: 'fmt', pod: 'fmt', licence: 'MIT', file: 'fmt' },
  { name: 'fast_float', tag: 'fastFloat', pod: 'fast_float', licence: 'MIT', file: 'fast_float' },
  { name: 'LLVM (in Hermes)', licence: 'Apache-2.0 WITH LLVM-exception', file: 'llvm' },
  { name: 'libyuv (in CameraX)', licence: 'BSD-3-Clause', file: 'libyuv', only: 'android' },
  // Android has Hermes in its Gradle list.
  { name: 'Hermes', pod: 'hermes-engine', licence: 'MIT', only: 'ios' },
  {
    name: 'SocketRocket',
    pod: 'SocketRocket',
    licence: 'BSD-3-Clause',
    file: 'socketrocket',
    only: 'ios',
  },
  { name: 'ZXingObjC (in expo-camera)', licence: 'Apache-2.0', file: 'zxingobjc', only: 'ios' },
]

/** Pod versions of a Podfile.lock, subspecs folded into their pod. */
function podVersions(lockfile) {
  return new Map(
    [...section(lockfile, 'PODS').matchAll(/^ {2}- "?([^\s/"]+)(?:\/[^\s"]+)? \(([^)]+)\)/gm)].map(
      (m) => [m[1], m[2]],
    ),
  )
}

const section = (lockfile, title) =>
  new RegExp(`^${title}:\\n([\\s\\S]*?)(?:\\n\\n|(?![\\s\\S]))`, 'm').exec(lockfile)?.[1] ?? ''

/**
 * The third-party pods of a Podfile.lock: those of a spec repository, and the C++ ones that
 * React Native ships prebuilt. Every other pod comes from an npm package.
 */
function thirdPartyPods(lockfile) {
  const remote = [...section(lockfile, 'SPEC REPOS').matchAll(/^ {4}- "?([^\s"]+)"?$/gm)]
  const prebuilt = [
    ...section(lockfile, 'EXTERNAL SOURCES').matchAll(
      /^ {2}"?([^\s":]+)"?:\n {4}:path: "?build\/rndeps-facades\//gm,
    ),
  ]
  return [...remote, ...prebuilt].map((m) => m[1])
}

/** The version of ZXingObjC that expo-camera builds in. */
function zxingObjcVersion() {
  const spm = JSON.parse(read(ROOT, 'node_modules/expo-camera/spm.config.json'))
  const found = spm.products
    .flatMap((product) => product.spmPackages ?? [])
    .find((p) => p.productName === 'ZXingObjC')
  if (!found) throw new Error('expo-camera no longer builds ZXingObjC in: update this script.')
  return String(found.version.revision ?? found.version).slice(0, 12)
}

/** The compiled-in libraries of a platform; iOS takes its versions from the Podfile.lock. */
function compiledIn(platform, lockfile) {
  const toml = read(ROOT, 'node_modules/react-native/gradle/libs.versions.toml')
  const pods = lockfile === undefined ? new Map() : podVersions(lockfile)
  return COMPILED_IN.filter((l) => !l.only || l.only === platform).map((l) => {
    const must = (version) => {
      if (!version)
        throw new Error(`${l.name} is no longer where it was: update scripts/licences.js.`)
      return version
    }
    let version = ''
    if (l.file === 'zxingobjc') version = zxingObjcVersion()
    else if (platform === 'ios' && l.pod) version = must(pods.get(l.pod))
    else if (l.tag) {
      version = must(new RegExp(`^${l.tag}\\s*=\\s*"([^"]+)"`, 'm').exec(toml)?.[1]).replace(
        /_/g,
        '.',
      )
    }
    return { ...l, version }
  })
}

function compiledInTexts(library) {
  if (library.file === 'zxingobjc') {
    return [read(ROOT, 'LICENSE-APACHE'), read(TEXTS, 'zxingobjc-notice.txt')]
  }
  return [library.file ? read(TEXTS, `${library.file}.txt`) : metaLicence()]
}

/** Third-party pods that `COMPILED_IN` does not know yet; a check reports them as missing. */
function unknownPods(lockfile) {
  const known = new Set(COMPILED_IN.map((l) => l.pod))
  const versions = podVersions(lockfile)
  return thirdPartyPods(lockfile)
    .filter((name) => !known.has(name))
    .map((name) => ({ name, version: versions.get(name) ?? '' }))
}

// --- npm ---

/** Packages that a production install has. Host-only binaries never reach a phone. */
function npmLibraries(lock) {
  return unique(
    Object.entries(lock.packages)
      .filter(([where, p]) => where.startsWith('node_modules/') && !p.link)
      .filter(([, p]) => !p.dev && !p.devOptional && !p.os && !p.cpu)
      .map(([where, p]) => ({
        name: where.slice(where.lastIndexOf('node_modules/') + 'node_modules/'.length),
        version: p.version,
        licence: p.license ?? 'UNKNOWN',
        where,
      })),
  )
}

const MIT = (holder) => `MIT License

Copyright (c) ${holder}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
`

/** This app's own entry: its licences and notice. */
const OWN = { name: 'Neutrafi Remote', version: '', licence: 'MIT OR Apache-2.0' }

const metaLicence = () => read(ROOT, 'node_modules/react-native/LICENSE')

/** The texts of one npm package. Some publish none: then the text of its licence. */
function npmTexts(library) {
  const dir = path.join(ROOT, library.where)
  const manifest = JSON.parse(read(dir, 'package.json'))
  if (manifest.version !== library.version) {
    throw new Error(
      `${library.name}: installed ${manifest.version}, locked ${library.version}. Run npm ci.`,
    )
  }
  const found = fs
    .readdirSync(dir, { withFileTypes: true })
    .filter((e) => e.isFile() && /^(licen[cs]e|copying|notice|unlicense)/i.test(e.name))
    .map((e) => read(dir, e.name))
  if (found.length > 0) return found
  const repository = manifest.repository?.url ?? String(manifest.repository ?? '')
  // Meta's repositories publish many packages without their licence file.
  if (
    /(github\.com[/:])?(facebook|react)\/(react|react-native|metro|hermes|flow|dotslash)\b/.test(
      repository,
    )
  ) {
    return [metaLicence()]
  }
  const author = manifest.author?.name ?? String(manifest.author ?? '').replace(/\s*[<(].*$/, '')
  if (library.licence === 'MIT') return [MIT(author || `the ${library.name} authors`)]
  throw new Error(`${library.name}: no licence text for ${library.licence}.`)
}

// --- Android ---

/** The lines of libraries.txt: `group:artifact:version<TAB>licence names`, split by `|`. */
function androidLibraries(list) {
  return list
    .split('\n')
    .filter(Boolean)
    .map((line) => {
      const [coordinate, names] = line.split('\t')
      const [group, artifact, version] = coordinate.split(':')
      const licences = names ? names.split('|') : []
      return { name: `${group}:${artifact}`, version, group, artifact, licences }
    })
}

function cacheFiles(group, artifact, version) {
  const dir = path.join(
    process.env.GRADLE_USER_HOME ?? path.join(os.homedir(), '.gradle'),
    'caches/modules-2/files-2.1',
    group,
    artifact,
    version,
  )
  if (!fs.existsSync(dir)) return []
  return fs
    .readdirSync(dir)
    .flatMap((hash) => fs.readdirSync(path.join(dir, hash)).map((f) => path.join(dir, hash, f)))
}

function spdx(name) {
  if (/apache.*2/i.test(name)) return 'Apache-2.0'
  if (/\bMIT\b/i.test(name)) return 'MIT'
  if (name === 'BSD-3-Clause' || name === 'BSD License') return 'BSD-3-Clause'
  throw new Error(`Unknown licence "${name}": add it to scripts/licences.js after reading it.`)
}

/** LICENSE and NOTICE files inside a jar or aar; Apache-2.0 §4(d) wants the notices kept. */
function archiveTexts(files) {
  return files
    .filter((f) => /(?<!-sources)\.(jar|aar)$/.test(f))
    .flatMap((archive) =>
      execFileSync('unzip', ['-Z1', archive], { encoding: 'utf8' })
        .split('\n')
        .filter((entry) => /(^|\/)(LICENSE|NOTICE)(\.txt|\.md)?$/.test(entry))
        .map((entry) => execFileSync('unzip', ['-p', archive, entry], { encoding: 'utf8' })),
    )
}

/** The MIT and BSD texts of Android libraries, by the start of their group. */
function androidNotices(group, licences) {
  if (group.startsWith('com.facebook.')) return licences.includes('MIT') ? [metaLicence()] : []
  if (group.startsWith('io.github.expo')) return [read(ROOT, 'node_modules/expo/LICENSE')]
  if (group === 'org.brotli') return [MIT('the Brotli Authors')]
  if (group === 'com.parse.bolts') return [read(TEXTS, 'bolts.txt')]
  // CameraX is Apache-2.0 with libyuv inside; libyuv has its own entry.
  if (group === 'androidx.camera') return []
  if (licences.some((l) => l !== 'Apache-2.0')) {
    throw new Error(`${group}: add its ${licences.join(', ')} text to scripts/licences.js.`)
  }
  return []
}

function androidData(list) {
  const apache = read(ROOT, 'LICENSE-APACHE')
  return androidLibraries(list).map((library) => {
    const licences = [...new Set(library.licences.map(spdx))]
    if (licences.length === 0) throw new Error(`${library.name}: its POM names no licence.`)
    const texts = [
      ...(licences.includes('Apache-2.0') ? [apache] : []),
      ...androidNotices(library.group, licences),
      ...archiveTexts(cacheFiles(library.group, library.artifact, library.version)),
    ]
    return { name: library.name, version: library.version, licence: licences.join(', '), texts }
  })
}

// --- iOS ---

function iosData(lockfile) {
  const [unknown] = unknownPods(lockfile)
  if (unknown) throw new Error(`New pod ${unknown.name}: add its licence to scripts/licences.js.`)
  return compiledIn('ios', lockfile).map((l) => ({ ...l, texts: compiledInTexts(l) }))
}

// --- data files ---

/** `{ texts: { id: text }, libraries: [{ name, version, licence, texts: [id] }] }` */
function pack(libraries) {
  const texts = {}
  const rows = unique(libraries).map(({ name, version, licence, texts: full }) => {
    const ids = full.map((text) => {
      const clean = `${text.replace(/\r\n/g, '\n').trim()}\n`
      const id = crypto.createHash('sha256').update(clean).digest('hex').slice(0, 12)
      texts[id] = clean
      return id
    })
    return { name, version, licence, texts: [...new Set(ids)] }
  })
  const sorted = Object.fromEntries(Object.entries(texts).sort(([a], [b]) => a.localeCompare(b)))
  return `${JSON.stringify({ texts: sorted, libraries: rows }, null, 1)}\n`
}

/** What differs between the libraries that are there and the ones a data file lists. */
function differences(wanted, data) {
  const key = (l) => `${l.name} ${l.version}`.trim()
  const have = new Set(data.libraries.map(key))
  const want = new Set(wanted.map(key))
  return [
    ...[...want].filter((k) => !have.has(k)).map((k) => `missing: ${k}`),
    ...[...have].filter((k) => !want.has(k)).map((k) => `no longer there: ${k}`),
    ...data.libraries
      .filter((l) => l.texts.length === 0 || l.texts.some((id) => !data.texts[id]))
      .map((l) => `no text: ${key(l)}`),
  ]
}

function main(args) {
  const check = args[0] === '--check'
  const [platform, input] = check ? args.slice(1) : args
  const lock = () => JSON.parse(read(ROOT, 'package-lock.json'))
  const sources = {
    npm: {
      wanted: () => [OWN, ...npmLibraries(lock())],
      data: () => [
        { ...OWN, texts: ['NOTICE', 'LICENSE-MIT', 'LICENSE-APACHE'].map((f) => read(ROOT, f)) },
        ...npmLibraries(lock()).map((l) => ({ ...l, texts: npmTexts(l) })),
      ],
    },
    android: {
      wanted: () => [...androidLibraries(read(input)), ...compiledIn('android')],
      data: () => [
        ...androidData(read(input)),
        ...compiledIn('android').map((l) => ({ ...l, texts: compiledInTexts(l) })),
      ],
    },
    ios: {
      wanted: () => [...compiledIn('ios', read(input)), ...unknownPods(read(input))],
      data: () => iosData(read(input)),
    },
  }
  const source = sources[platform]
  if (!source || (platform !== 'npm' && !input)) {
    console.error('usage: licences.js [--check] npm | android <libraries.txt> | ios <Podfile.lock>')
    return 2
  }
  const file = path.join(DATA, `${platform}.json`)
  if (!check) {
    fs.mkdirSync(DATA, { recursive: true })
    fs.writeFileSync(file, pack(source.data()))
    console.log(`wrote ${path.relative(ROOT, file)}`)
    return 0
  }
  const problems = differences(source.wanted(), JSON.parse(read(file)))
  for (const problem of problems) console.error(problem)
  if (problems.length > 0) {
    console.error(
      `src/licences/${platform}.json is out of date: run node scripts/licences.js ${platform}`,
    )
    return 1
  }
  console.log(`licences up to date: ${platform}`)
  return 0
}

if (require.main === module) process.exitCode = main(process.argv.slice(2))

module.exports = { androidLibraries, differences, npmLibraries, pack, unknownPods }
