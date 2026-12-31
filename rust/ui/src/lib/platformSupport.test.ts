import { afterAll, describe, expect, it } from 'vitest'
import table from '../../../apps/desktop/platform-support.json'
import { appsCommands, resetAppsMock } from './mock/apps'
import { hostCommands } from './mock/host'
import { mockDiagnostics } from './mock/mockDiagnostics'
import { getOutputsState, resetOutputsMock } from './mock/outputsState'
import {
  exclusionsNote,
  groupsNote,
  PLATFORMS,
  setHostPlatform,
  supportsExclusions,
  supportsGroups,
  type Platform,
} from './platform'
import type { AppsState } from './appsApi'
import type { DropoutStatus } from './diagnosticsApi'
import type { HostPermissions } from './hostApi'

/** Every place in the UI that says what one system can do, per table row. */
async function claims(platform: Platform): Promise<Record<string, boolean[]>> {
  setHostPlatform(platform)
  resetAppsMock(platform, 'default')
  resetOutputsMock(platform, 'default')
  const apps = ((await appsCommands.apps_state!({})) as AppsState).capabilities!
  const outputs = (await getOutputsState()).capabilities!
  const host = hostCommands.host_permissions!({}) as HostPermissions
  const counts = mockDiagnostics<DropoutStatus>('diagnostics_dropouts').counts!
  return {
    liveCorrection: [host.liveCorrection],
    roomMeasurement: [host.roomMeasurement],
    bitPerfect: [host.bitPerfect],
    appBoost: [apps.maxLevel! > 100],
    exclusions: [supportsExclusions(platform), exclusionsNote(platform) === null, apps.exclusions],
    ducking: [apps.ducking!],
    outputGroups: [supportsGroups(platform), groupsNote(platform) === null, outputs.groups],
    groupSound: [outputs.groupSound],
    overloads: [counts.overloads !== null],
    underruns: [counts.underruns !== null],
    lateBlocks: [counts.lateBlocks !== null],
    refusedBlocks: [counts.refusedBlocks !== null],
  }
}

afterAll(() => setHostPlatform(''))

describe('the platform table', () => {
  it.each(PLATFORMS.map((platform) => platform.id))('matches the UI on %s', async (platform) => {
    for (const [id, answers] of Object.entries(await claims(platform))) {
      const row = table.find((entry) => entry.id === id)
      expect(row, `no row for ${id}`).toBeDefined()
      expect(answers, id).toEqual(answers.map(() => row![platform] === true))
    }
  })
})
