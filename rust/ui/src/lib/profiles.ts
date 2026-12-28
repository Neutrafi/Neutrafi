import type { OnlineAttribution } from './eqOnlineApi'
import { DEFAULT_ROOM_TARGET } from './roomTargets'
import {
  presetById,
  targetParams,
  targetShape,
  type TargetPresetId,
  type TargetValues,
} from './target'
import type {
  HeadphoneCorrection,
  Profile,
  ProfileKind,
  ProfileSummary,
  ProfileTargetPreset,
  TargetRef,
} from '../types'

export const DEFAULT_PROFILE_ID = 'studio-room'
/** The profile an output without a correction uses (`FLAT_ID` in profile_store.rs). */
export const FLAT_PROFILE_ID = 'flat'

export const FALLBACK_PROFILE_SUMMARIES: ReadonlyArray<ProfileSummary> = [
  { id: 'studio-room', name: 'Studio room', meta: 'Speaker & room', kind: 'room' },
  { id: 'flat', name: 'Flat', meta: 'No correction', kind: 'flat' },
]

const PROFILE_PRESET_BY_ID: Record<TargetPresetId, ProfileTargetPreset> = {
  flat: 'flat',
  'more-bass': 'moreBass',
  'less-bass': 'lessBass',
}

const TARGET_ID_BY_PROFILE_PRESET: Record<ProfileTargetPreset, TargetPresetId> = {
  flat: 'flat',
  moreBass: 'more-bass',
  lessBass: 'less-bass',
}

function baseProfile(
  id: string,
  name: string,
  presetId: TargetPresetId,
  values: TargetValues,
): Profile {
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id,
    name,
    output: {
      platform: 'any',
      deviceUid: 'any',
      sampleRate: 48000,
      channelMap: ['L', 'R'],
    },
    correction: { mode: 'none' },
    eq: {
      target: targetRef(presetId, values),
    },
    safety: {
      headroomDb: presetId === 'flat' ? 0 : 3,
      autoGain: true,
      limiterCeilingDbfs: -0.3,
    },
    latencyMode: 'zeroLatency',
    provenance: [],
  }
}

/** Profiles every install starts with; anything else was made by the user. */
const STARTER_PROFILE_IDS: ReadonlySet<string> = new Set([DEFAULT_PROFILE_ID, FLAT_PROFILE_ID])

export function hasOwnProfile(profiles: ReadonlyArray<ProfileSummary>): boolean {
  return profiles.some(({ id }) => !STARTER_PROFILE_IDS.has(id))
}

/** The profiles to choose from. Without a correction a profile changes nothing; Flat stands for all of those. */
export function pickableProfiles(
  profiles: ReadonlyArray<ProfileSummary>,
  activeId: string,
): ProfileSummary[] {
  return profiles.filter(
    ({ id, kind }) => kind !== 'flat' || id === FLAT_PROFILE_ID || id === activeId,
  )
}

/** Starter documents used on a fresh install and by the browser mock. */
export function seedProfiles(): Profile[] {
  const studio = baseProfile('studio-room', 'Studio room', 'flat', presetById('flat').values)
  // A small demonstration correction keeps the browser mock on the same
  // signal path as the desktop app: correction bands live on the dedicated
  // Correction stage.
  studio.correction = {
    mode: 'room',
    profileId: 'room-studio-room',
    path: 'room/room-studio-room/profile.json',
    sha256: '0'.repeat(64),
    bands: [
      {
        enabled: true,
        kind: 'peaking',
        frequencyHz: 80,
        gainDb: -3,
        q: 4,
        channel: 'both',
      },
      {
        enabled: true,
        kind: 'peaking',
        frequencyHz: 180,
        gainDb: 2,
        q: 3,
        channel: 'both',
      },
    ],
    preampDb: -2,
    target: DEFAULT_ROOM_TARGET,
  }
  return [studio, baseProfile('flat', 'Flat', 'flat', presetById('flat').values)]
}

export function targetPresetId(target: TargetRef): TargetPresetId {
  return TARGET_ID_BY_PROFILE_PRESET[target.preset] ?? 'flat'
}

export function targetValues(target: TargetRef): TargetValues {
  const preset = presetById(targetPresetId(target)).values
  return {
    bassDb: target.params?.bassDb ?? preset.bassDb,
    tiltDb: target.params?.tiltDbAt20k ?? preset.tiltDb,
    trebleDb: target.params?.trebleDb ?? preset.trebleDb,
    earGainDb: target.shape?.earGainDb ?? preset.earGainDb,
  }
}

export function targetRef(presetId: TargetPresetId, values: TargetValues): TargetRef {
  return {
    preset: PROFILE_PRESET_BY_ID[presetId],
    params: targetParams(values),
    shape: targetShape(values),
  }
}

export function profileSummary(profile: Profile): ProfileSummary {
  const kind: ProfileKind =
    profile.correction.mode === 'headphone'
      ? 'headphone'
      : profile.correction.mode === 'room'
        ? 'room'
        : 'flat'
  const meta =
    kind === 'headphone'
      ? 'Headphone · import only'
      : kind === 'flat'
        ? 'No correction'
        : 'Speaker & room'
  return { id: profile.id, name: profile.name, kind, meta }
}

function suggestedCorrectionHeadroom(correction: HeadphoneCorrection): number {
  let maxBoost = 0
  for (const band of correction.bands) {
    if (band.enabled && ['peaking', 'lowShelf', 'highShelf'].includes(band.kind)) {
      maxBoost = Math.max(maxBoost, band.gainDb)
    }
  }
  for (const point of correction.points) {
    maxBoost = Math.max(maxBoost, point.db)
  }
  return Math.min(24, Math.max(0, maxBoost))
}

/** One profile per correction text, so saving it again does not add another. */
export function headphoneProfileId(correction: HeadphoneCorrection): string {
  return `headphone-${correction.fileSha256.slice(0, 12)}`
}

export function makeHeadphoneProfile(
  correction: HeadphoneCorrection,
  now: Date = new Date(),
  online?: OnlineAttribution,
): Profile {
  const credit = online
    ? onlineCredit(online)
    : { source: correction.source, licence: 'user-supplied; source terms apply' }
  const provenance = {
    ...credit,
    retrievedAt: now.toISOString(),
    sha256: correction.fileSha256,
  }
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id: headphoneProfileId(correction),
    name: `Headphones · ${correction.modelName}`,
    output: {
      platform: 'any',
      deviceUid: 'any',
      sampleRate: 48000,
      channelMap: ['L', 'R'],
    },
    correction: { mode: 'headphone', ...correction },
    eq: {
      // The Target belongs to the output; the app never plays this one.
      target: targetRef('flat', presetById('flat').values),
    },
    safety: {
      headroomDb: Math.min(24, Math.max(3, suggestedCorrectionHeadroom(correction))),
      autoGain: true,
      limiterCeilingDbfs: -0.3,
    },
    latencyMode: 'zeroLatency',
    provenance: [provenance],
  }
}

const CONVERTED = 'Neutrafi converted OPRA parametric EQ to AutoEQ'

/** Reads back what `onlineCredit` wrote, or null for a file of the person's own. */
export function parseOnlineCredit(source: string, licence: string): OnlineAttribution | null {
  const parts = source.split(' · ')
  if (parts.pop() !== CONVERTED || parts.length < 4) return null
  const address = (part: string | undefined) => part?.startsWith('http') === true
  const link = address(parts.at(-1)) && address(parts.at(-2)) ? parts.pop()! : null
  const sourceUrl = parts.pop()!
  const sourceName = parts.pop()!
  const [author, ...details] = parts
  const split = licence.lastIndexOf(' · ')
  return {
    author,
    details: details.join(' · '),
    link,
    sourceName,
    sourceUrl,
    licenceName: licence.slice(0, split),
    licenceUrl: licence.slice(split + 3),
  }
}

/** The credit that is saved with a correction or EQ from an online source. */
export function onlineCredit(online: OnlineAttribution): { source: string; licence: string } {
  return {
    source: [
      online.author,
      online.details,
      online.sourceName,
      online.sourceUrl,
      ...(online.link ? [online.link] : []),
      CONVERTED,
    ].join(' · '),
    licence: `${online.licenceName} · ${online.licenceUrl}`,
  }
}
