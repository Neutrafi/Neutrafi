import { useState, type ReactNode, type RefObject } from 'react'
import { AlertTriangle, Armchair, AudioWaveform, Check, Mic, Speaker, Volume2 } from 'lucide-react'
import { type StepProps } from './shared'
import { Button } from '@/components/ui/button'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { RoomPicture } from '@/components/calibrate/RoomPicture'
import {
  isBassOnlyInput,
  knownMicFromName,
  rememberMicForDevice,
  type KnownMic,
} from '@/lib/deviceHints'
import { isTauri } from '@/lib/api'
import { phoneCalibrationFor } from '@/lib/phoneCalibration'
import {
  MIC_FILES,
  SURVEY_AREAS,
  isFoundSetup,
  spotProgress,
  timingInUse,
  type MicSource,
  type TimingReference,
} from '@/lib/survey'
import { useMicImport } from './MicStep'
import { ChangeSetupSheet, type ChangeSetupFocus } from './ChangeSetupSheet'
import { MicFileDetails } from './MicFileDetails'
import { AreaStep } from './AreaStep'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import { NO_MIC_PROMPT_LINUX, WINDOWS_MIC_PRIVACY, hostOpenSystemSettings } from '@/lib/hostApi'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { usePhone } from '@/hooks/usePhone'
import { PhoneCalibrationPanel } from './PhoneCalibrationPanel'

/* ------------------------------------------------------------------ */
/* Step 1 — Ready when you are                                         */
/* ------------------------------------------------------------------ */

export interface MicRowModel {
  /** The microphone the setup card names. */
  name: string
  /** The toned status line under the name; null without a microphone. */
  detail: string | null
  tone: 'live' | 'warn' | null
  /** Variant body, shown under the status line. */
  body: string | null
  /** No calibration file on a device mic: offer the file import or an opt-out. */
  offersUpload: boolean
}

const BASS_ONLY_BODY = 'Correction covers the bass, 20–350 Hz. You can choose full range later.'

/**
 * The microphone row of the setup card, one variant per mic kind (the board's
 * "Confirm your setup · Other mics"). `phoneApproved` is the W16 phone-model
 * compensation flag (nf-room `phone_model`); the shipped table is empty, so
 * live phones render as uncalibrated until the owner measures models.
 */
export function micRow(input: {
  micSource: MicSource
  deviceName: string | null
  knownMic: KnownMic | null
  /** A built-in, webcam or headset mic. */
  bassOnly: boolean
  /** The calibration file in use, when one is active. */
  activeFile: { serial: string | null } | null
  phoneName: string | null
  phoneApproved: boolean
}): MicRowModel {
  const { micSource, deviceName, knownMic, bassOnly, activeFile, phoneName, phoneApproved } = input
  const name = micSource === 'phone' ? (phoneName ?? 'Your phone') : deviceName || 'No input'
  if (activeFile) {
    return {
      name,
      detail: activeFile.serial
        ? `Calibration for serial ${activeFile.serial} found`
        : 'Calibration file found',
      tone: 'live',
      body: null,
      offersUpload: false,
    }
  }
  if (micSource === 'phone') {
    return phoneApproved
      ? {
          name,
          detail: 'Approved model · built-in compensation',
          tone: 'live',
          body: 'Neutrafi has measured this phone model and corrects for it.',
          offersUpload: false,
        }
      : {
          name,
          detail: 'Uncalibrated phone',
          tone: 'warn',
          body: BASS_ONLY_BODY,
          offersUpload: false,
        }
  }
  if (!deviceName) return { name, detail: null, tone: null, body: null, offersUpload: false }
  if (bassOnly) {
    return {
      name,
      detail: 'Not a measurement mic',
      tone: 'warn',
      body: BASS_ONLY_BODY,
      offersUpload: true,
    }
  }
  return {
    name,
    detail: `${knownMic ? 'No calibration' : 'Unknown mic'}, assumed flat`,
    tone: 'warn',
    body: null,
    offersUpload: true,
  }
}

/** One setup row: icon, label and value, a detail line, then the action. */
function SetupRow({
  icon,
  label,
  value,
  detail,
  detailAside,
  detailRole,
  detailTestId,
  tone = null,
  testId,
  action,
  children,
}: {
  icon: ReactNode
  label: string
  value: string
  detail: string | null
  detailAside?: ReactNode
  detailRole?: 'status' | 'alert'
  detailTestId?: string
  tone?: 'live' | 'warn' | null
  testId?: string
  action?: ReactNode
  children?: ReactNode
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className="flex flex-1 items-center gap-3.5 py-3 first:pt-0 last:pb-0"
      data-testid={testId}
    >
      <span
        className="nf-control flex h-[42px] w-[42px] shrink-0 items-center justify-center rounded-full"
        aria-hidden="true"
      >
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <p className="text-[14.5px] font-semibold leading-5">
          <span>{label}</span>
          <span className="mx-1.5 text-[var(--nf-color-text-secondary)]" aria-hidden="true">
            ·
          </span>
          <span>{value}</span>
        </p>
        {detail || detailAside ? (
          <div className="mt-0.5 flex flex-wrap items-center gap-x-2.5 gap-y-0.5">
            {detail ? (
              <p
                className="flex items-start gap-1.5 text-[12px] leading-4"
                data-testid={detailTestId}
                role={detailRole}
                style={{
                  color:
                    tone === 'live'
                      ? 'var(--nf-color-feedback-live)'
                      : tone === 'warn'
                        ? 'var(--nf-color-feedback-warning)'
                        : 'var(--nf-color-text-secondary)',
                }}
              >
                {tone === 'live' && (
                  <Check className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                )}
                {tone === 'warn' && (
                  <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                )}
                <span>{detail}</span>
              </p>
            ) : null}
            {detailAside}
          </div>
        ) : null}
        {children}
      </div>
      {action ? <div className="flex shrink-0 flex-col items-end gap-1.5">{action}</div> : null}
    </div>
  )
}

const TIMING_COPY: Record<TimingReference, { value: string; detail: string }> = {
  acoustic: {
    value: 'Automatic (acoustic)',
    detail: 'Each sweep is lined up by its own sound. Arrival times need a loopback cable.',
  },
  loopback: { value: 'Loopback cable', detail: 'The loopback cable keeps time with each capture.' },
  none: { value: 'None · magnitude only', detail: 'No phase alignment or time-of-flight' },
}

const PHONE_TIMING = {
  value: 'Automatic (acoustic)',
  detail: 'A click before and after each sweep keeps the phone in time.',
}

const ONE_CHANNEL_LOOPBACK =
  'This input has one channel, so it cannot take a loopback cable. The sweep still runs, but arrival times stay empty.'

export function SetupStep({
  state,
  engine,
  measurementAvailable = true,
  onPhoneTakesChange,
  headingRef,
  verify = false,
}: StepProps & {
  measurementAvailable?: boolean
  onPhoneTakesChange?: (unsaved: boolean) => void
  headingRef?: RefObject<HTMLHeadingElement | null>
  /** The Verify flow's Setup step: no listening area row. */
  verify?: boolean
}) {
  const { draft } = state
  const authorized = state.permission === 'authorized'
  const denied = state.permission === 'denied' || state.permission === 'restricted'
  const checking = state.devicesBusy || state.permissionBusy
  const phoneMic = draft.setup.micSource === 'phone'
  const [sheetFocus, setSheetFocus] = useState<ChangeSetupFocus | null>(null)
  const [areaOpen, setAreaOpen] = useState(false)
  // The phone names itself when it pairs; the label is what the row shows.
  const { phone, paired } = usePhone(draft.setup.phoneId)
  const phoneName = phone?.label ?? null
  const micImport = useMicImport(state, engine)
  const phoneCalibration = phone && phoneCalibrationFor(micImport.library, phone, paired)
  const host = useHostPermissions()
  const onMac = host?.platform === 'macos'
  const [settingsError, setSettingsError] = useState<string | null>(null)

  const selectedDevice = state.inputs.find((device) => device.uid === draft.setup.inputUid) ?? null
  const imported = draft.importedMic ?? null
  const importedActive = draft.micId === 'imported' && imported !== null
  const bassOnly = !phoneMic && selectedDevice !== null && isBassOnlyInput(selectedDevice)
  const row = micRow({
    micSource: draft.setup.micSource ?? 'device',
    // The name kept in the draft, until the list says that no microphone is there.
    deviceName: selectedDevice?.name || (state.devicesError ? null : draft.setup.input) || null,
    knownMic: selectedDevice ? knownMicFromName(selectedDevice.name) : null,
    bassOnly,
    activeFile: importedActive ? imported : null,
    phoneName,
    // The shipped phone-model table is empty; no approved model is listed.
    phoneApproved: false,
  })
  const flat =
    !phoneMic && draft.micId === 'native' && draft.setup.flatMicFor === draft.setup.inputUid
  // A mic that is trusted in the bass only keeps its warning after that choice.
  const plainFlat = flat && !bassOnly
  const flatNote = MIC_FILES[0].note
  const fileOrientation = importedActive ? (imported?.orientation ?? 0) : 0
  const mismatch = importedActive && fileOrientation !== draft.orientation

  const timingUsed = timingInUse(draft.setup)
  const timing = phoneMic ? PHONE_TIMING : TIMING_COPY[timingUsed]
  const timingAttention =
    !phoneMic && draft.setup.timing === 'loopback' && timingUsed !== 'loopback'
  const showTimingRow = draft.setup.timing !== 'acoustic' || timingAttention
  const pair = draft.setup.outputPair ?? 0
  // Verify plays one sweep at the seat, so there are no spots around it.
  const spots = verify ? 0 : Math.max(0, spotProgress(state).planned - 1)

  const showPermission = !phoneMic && !authorized
  const permissionStatus = denied
    ? 'Microphone access is denied.'
    : 'Neutrafi needs microphone access to measure.'
  const permissionDetail = denied
    ? host?.platform === 'windows'
      ? 'Open Settings › Privacy & security › Microphone, let desktop apps access the microphone, then choose Refresh devices.'
      : 'Open System Settings › Privacy & Security › Microphone, enable Neutrafi, then check again.'
    : !onMac
      ? host?.platform === 'linux'
        ? NO_MIC_PROMPT_LINUX
        : host?.platform === 'windows'
          ? WINDOWS_MIC_PRIVACY
          : ROOM_MEASUREMENT_UNAVAILABLE
      : 'Allow microphone asks macOS for permission now. Without it Neutrafi cannot measure.'

  const permissionActions = showPermission ? (
    <>
      {host?.platform !== 'windows' && (
        <Button
          size="sm"
          onClick={() => (denied ? void engine.loadDevices() : void engine.requestPermission())}
          disabled={checking}
          data-testid="permission-request"
        >
          {denied ? 'Check again' : 'Allow microphone'}
        </Button>
      )}
      {(denied || (host?.platform === 'windows' && !authorized)) && host?.canOpenSettings && (
        <Button
          size="sm"
          variant="secondary"
          onClick={() =>
            void hostOpenSystemSettings('microphone').catch((error: unknown) =>
              setSettingsError(error instanceof Error ? error.message : String(error)),
            )
          }
        >
          {host?.platform === 'windows' ? 'Open Settings' : 'Open System Settings'}
        </Button>
      )}
    </>
  ) : null

  const addFile = !phoneMic && !importedActive && row.offersUpload
  const micAction = showPermission ? (
    permissionActions
  ) : (
    <>
      {addFile && (
        <Button
          variant="secondary"
          size="sm"
          onClick={() => micImport.openPicker()}
          disabled={micImport.importing}
          data-testid="setup-mic-upload"
        >
          Add file
        </Button>
      )}
      <Button
        variant="secondary"
        size="sm"
        onClick={() => setSheetFocus('mic')}
        data-testid="setup-change-mic"
      >
        Change
      </Button>
    </>
  )

  const title = verify ? 'Verify at your seat' : 'Ready when you are'
  const subtitle = isFoundSetup(state) ? 'This is what Neutrafi found.' : 'This is your setup.'

  if (!measurementAvailable) {
    return (
      <section className="nf-card flex flex-1 flex-col p-6 lg:p-8">
        <h1
          ref={headingRef}
          tabIndex={-1}
          className="font-display text-[28px] font-semibold leading-[34px] tracking-[-0.02em] focus:outline-none"
        >
          Setup
        </h1>
        <p className="mt-1.5 text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
          {ROOM_MEASUREMENT_UNAVAILABLE} You can try the demo room or import a headphone profile
          from Calibrate.
        </p>
      </section>
    )
  }

  return (
    <>
      <section className="nf-card flex flex-1 flex-col p-6 lg:p-8">
        <div className="grid flex-1 gap-8 lg:grid-cols-[minmax(0,468px)_minmax(0,1fr)]">
          <div className="flex min-w-0 flex-col">
            <div>
              <h1
                ref={headingRef}
                tabIndex={-1}
                className="font-display text-[28px] font-semibold leading-[34px] tracking-[-0.02em] focus:outline-none"
              >
                {title}
              </h1>
              <div className="mt-1.5 flex flex-wrap items-center justify-between gap-x-3">
                <p className="text-[13.5px] leading-5 text-[var(--nf-color-text-secondary)]">
                  {subtitle}
                </p>
                {!phoneMic && (
                  <Button
                    variant="ghost"
                    size="sm"
                    className="h-auto px-1 py-0 text-[12px] font-medium text-[var(--nf-color-text-secondary)]"
                    onClick={() => void engine.loadDevices()}
                    disabled={checking}
                  >
                    Refresh devices
                  </Button>
                )}
              </div>
            </div>

            <div className="mt-4 flex flex-1 flex-col divide-y divide-[var(--nf-color-border-subtle)]">
              <SetupRow
                icon={<Mic className="h-4 w-4" />}
                label="Microphone"
                value={row.name}
                detail={showPermission ? permissionStatus : plainFlat ? flatNote : row.detail}
                detailAside={
                  !showPermission && !flat && row.offersUpload ? (
                    <Button
                      variant="ghost"
                      size="sm"
                      className="h-auto px-0 py-0 text-[12px] font-medium text-[var(--nf-color-text-secondary)] underline underline-offset-2 hover:text-[var(--nf-color-text-primary)]"
                      onClick={() => {
                        engine.setMic('native', draft.orientation)
                        if (draft.setup.inputUid) rememberMicForDevice(draft.setup.inputUid, null)
                        engine.setSetup({ flatMicFor: draft.setup.inputUid })
                      }}
                      data-testid="setup-mic-uncalibrated"
                    >
                      Continue uncalibrated
                    </Button>
                  ) : undefined
                }
                detailRole={showPermission ? 'status' : undefined}
                detailTestId={showPermission ? 'permission-status' : undefined}
                tone={showPermission ? 'warn' : plainFlat ? null : row.tone}
                testId="setup-row-microphone"
                action={micAction}
              >
                {showPermission ? (
                  <p className="mt-1 text-[12px] leading-4 text-[var(--nf-color-text-secondary)]">
                    {permissionDetail}
                  </p>
                ) : (
                  <>
                    {!plainFlat && row.body && (
                      <p className="mt-1 text-[12px] leading-4 text-[var(--nf-color-text-secondary)]">
                        {row.body}
                      </p>
                    )}
                    {phoneMic && (
                      <p
                        className="mt-1 text-[12px] leading-4 text-[var(--nf-color-text-secondary)]"
                        data-testid="mic-source-note"
                      >
                        {state.phone === 'paired'
                          ? 'Your phone joined this survey and records each sweep. Phone microphones are not reference grade.'
                          : 'Press Join survey on the phone, or pair it after this step. It records each sweep. Phone microphones are not reference grade.'}
                      </p>
                    )}
                    {importedActive && mismatch && imported && (
                      <MicFileDetails
                        imported={imported}
                        orientation={draft.orientation}
                        onChange={(orientation) => engine.setMic('imported', orientation)}
                      />
                    )}
                  </>
                )}
                {micImport.importError && (
                  <p
                    className="mt-1 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
                    data-testid="mic-import-error"
                    role="alert"
                  >
                    <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                    {micImport.importError}
                  </p>
                )}
                {state.devicesError && (
                  <p
                    className="mt-1 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
                    data-testid="devices-error"
                    role="alert"
                  >
                    <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                    {state.devicesError}
                  </p>
                )}
                {settingsError && (
                  <p
                    className="mt-1 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
                    role="alert"
                  >
                    <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                    {settingsError}
                  </p>
                )}
              </SetupRow>

              <SetupRow
                icon={<Volume2 className="h-4 w-4" />}
                label="Output"
                value={draft.setup.output || '—'}
                detail={`Speakers on outputs ${pair + 1} and ${pair + 2}`}
                testId="setup-row-output"
                action={
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => setSheetFocus('output')}
                    data-testid="setup-change"
                  >
                    Change
                  </Button>
                }
              />

              <SetupRow
                icon={
                  <span className="flex">
                    <Speaker className="h-4 w-3.5" />
                    <Speaker className="h-4 w-3.5" />
                  </span>
                }
                label="Speakers"
                value={draft.setup.channelMode === 'stereo' ? 'Left and right' : 'Both together'}
                detail={
                  draft.setup.channelMode === 'stereo'
                    ? 'Each one is measured on its own'
                    : 'One sweep plays on both speakers at once. They share one correction.'
                }
                testId="setup-row-speakers"
                action={
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => setSheetFocus('speakers')}
                    data-testid="setup-change-speakers"
                  >
                    Change
                  </Button>
                }
              />

              {!verify && (
                <SetupRow
                  icon={<Armchair className="h-4 w-4" />}
                  label="Listening area"
                  value={SURVEY_AREAS[draft.area].label}
                  detail={`${spotProgress(state).planned} spots`}
                  testId="setup-row-area"
                  action={
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => setAreaOpen(true)}
                      data-testid="setup-change-area"
                    >
                      Change
                    </Button>
                  }
                />
              )}

              {showTimingRow && (
                <SetupRow
                  icon={<AudioWaveform className="h-4 w-4" />}
                  label="Timing"
                  value={timing.value}
                  detail={timingAttention ? ONE_CHANNEL_LOOPBACK : timing.detail}
                  tone={timingAttention ? 'warn' : null}
                  testId="setup-row-timing"
                  action={
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => setSheetFocus('timing')}
                      data-testid="setup-change-timing"
                    >
                      Change
                    </Button>
                  }
                />
              )}
            </div>

            {phoneMic && isTauri && (
              <div className="mt-3">
                <PhoneCalibrationPanel
                  // Recordings of one phone never go into the file of another.
                  key={phone?.id}
                  state={state}
                  phone={phone}
                  library={micImport.library}
                  importText={micImport.importText}
                  onUnsavedChange={onPhoneTakesChange}
                />
              </div>
            )}
          </div>

          {/* Nearer the card's edge than the text. Never so low that the labels get too small. */}
          <div className="relative hidden min-h-[420px] rounded-[14px] border border-[var(--nf-color-border-subtle)] bg-[color-mix(in_srgb,var(--nf-color-surface-base)_45%,transparent)] lg:-my-4 lg:-mr-4 lg:block">
            <div className="absolute inset-x-9 inset-y-6">
              <RoomPicture spots={spots} className="h-full" />
            </div>
          </div>
        </div>
      </section>

      {areaOpen && (
        <AccessibleDialog
          title="Listening area"
          description="Choose where you listen. The first spot is always your seat."
          onClose={() => setAreaOpen(false)}
          widthClass="max-w-[720px]"
          footer={
            <Button size="sm" onClick={() => setAreaOpen(false)}>
              Done
            </Button>
          }
        >
          <AreaStep state={state} engine={engine} />
        </AccessibleDialog>
      )}

      {sheetFocus && (
        <ChangeSetupSheet
          state={state}
          engine={engine}
          micImport={micImport}
          phoneName={phoneName}
          phoneFile={phoneCalibration?.own ? phoneCalibration.file : null}
          focus={sheetFocus}
          onClose={() => setSheetFocus(null)}
        />
      )}
      {micImport.input}
    </>
  )
}
