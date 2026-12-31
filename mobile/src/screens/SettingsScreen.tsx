import { useState } from 'react'
import { Alert, Modal, Pressable, ScrollView, Text, useWindowDimensions, View } from 'react-native'
import { SafeAreaView } from 'react-native-safe-area-context'

import { BrandMark } from '../components/BrandMark'
import { LinkRow, openWebPage, PRIVACY_URL, SUPPORT_URL } from '../components/LinkRow'
import {
  backdrop,
  Body,
  Button,
  Card,
  column,
  Divider,
  Dot,
  Eyebrow,
  Meta,
  Screen,
  SectionTitle,
  StatusBadge,
  Title,
} from '../components/ui'
import { dismissLabel, useAnnouncement } from '../components/Notice'
import { APP_VERSION } from '../config'
import { shareEventLog } from '../log/shareLog'
import { PROTOCOL_VERSION } from '../protocol/types'
import { useApp } from '../state/AppState'
import { useTheme } from '../theme/ThemeProvider'
import { ACCENTS, DEFAULT_ACCENT, type AccentName } from '../theme/tokens'
import { LicencesSheet } from './LicencesSheet'

const ACCENT_NAMES = Object.keys(ACCENTS) as AccentName[]

export function SettingsScreen() {
  const { theme, accentName, setAccent } = useTheme()
  const { fontScale } = useWindowDimensions()
  // With large text the two desktop buttons take a line each.
  const half = { flexGrow: 1, flexShrink: 1, flexBasis: 120 * fontScale }
  const {
    desktopName,
    connection,
    capabilities,
    forget,
    reconnect,
    sendPhoneLog,
    snapshot,
    notice,
    clearNotice,
    mode,
  } = useApp()
  useAnnouncement(notice)
  const [licencesOpen, setLicencesOpen] = useState(false)
  const [protocolOpen, setProtocolOpen] = useState(false)
  const [logStatus, setLogStatus] = useState<string | null>(null)
  const canSendLog = connection === 'connected' && capabilities.includes('phone_log')
  const desktopLabel = mode === 'mock' ? 'Demo desktop' : desktopName || 'Desktop'
  const sendLogHint =
    connection !== 'connected'
      ? 'Connect to your desktop to send the log.'
      : mode === 'mock'
        ? 'The demo desktop does not keep phone logs.'
        : 'This desktop is too old to keep phone logs.'

  const onShareLog = async () => {
    const problem = await shareEventLog()
    if (problem) setLogStatus(problem)
  }

  const onSendLog = async () => {
    setLogStatus('Sending the log…')
    try {
      await sendPhoneLog()
      setLogStatus('Log sent to the desktop. It is saved next to the desktop app log.')
    } catch (error) {
      setLogStatus(
        `Could not send the log: ${error instanceof Error ? error.message : 'unknown error'}`,
      )
    }
  }

  const forgetCopy =
    connection === 'connected'
      ? 'This phone and the desktop forget each other. Pair again to reconnect.'
      : 'This phone forgets the desktop. The desktop is offline, so it still lists this phone until you remove it there.'

  return (
    <Screen>
      <View style={{ gap: 2 }}>
        <Title>Settings</Title>
        <Meta>Companion app · no cloud</Meta>
      </View>

      <Card style={{ gap: 12 }}>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
          <BrandMark size={44} />
          <View style={{ flex: 1 }}>
            <SectionTitle>Neutrafi Remote</SectionTitle>
            <Meta style={{ marginTop: 2 }}>Version {APP_VERSION}</Meta>
          </View>
        </View>
        <Divider />
        <View style={{ gap: 6 }}>
          <Eyebrow>Paired desktop</Eyebrow>
          <View
            style={{
              flexDirection: 'row',
              flexWrap: 'wrap',
              alignItems: 'center',
              justifyContent: 'space-between',
              gap: 8,
            }}
          >
            <Text
              style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600', flexShrink: 1 }}
            >
              {desktopLabel}
            </Text>
            <StatusBadge
              label={connection === 'connected' ? 'Connected' : 'Offline'}
              tone={connection === 'connected' ? 'live' : 'neutral'}
            />
          </View>
          <Meta>{snapshot?.output?.name ?? 'No output'}</Meta>
        </View>
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8 }}>
          <Button
            label={connection === 'connecting' ? 'Connecting…' : 'Reconnect'}
            variant="secondary"
            height={44}
            disabled={connection === 'connecting'}
            onPress={() => void reconnect()}
            style={half}
          />
          <Button
            label="Forget"
            variant="danger"
            height={44}
            onPress={() =>
              Alert.alert('Forget this desktop?', forgetCopy, [
                { text: 'Cancel', style: 'cancel' },
                { text: 'Forget', style: 'destructive', onPress: () => void forget() },
              ])
            }
            style={half}
          />
        </View>
      </Card>

      {notice ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={dismissLabel(notice)}
          accessibilityLiveRegion="polite"
          onPress={clearNotice}
          style={{ minHeight: 44, justifyContent: 'center' }}
        >
          <Text style={{ color: theme.signal.warning, fontSize: 13 }}>{notice}</Text>
        </Pressable>
      ) : null}

      <Card style={{ gap: 12 }}>
        <SectionTitle>Appearance</SectionTitle>
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'space-between' }}>
          {ACCENT_NAMES.map((name) => {
            const selected = name === accentName
            const color = ACCENTS[name][theme.mode][0]
            const isDefault = name === DEFAULT_ACCENT
            return (
              <Pressable
                key={name}
                accessibilityRole="button"
                accessibilityLabel={isDefault ? `${name} accent (default)` : `${name} accent`}
                accessibilityState={{ selected }}
                onPress={() => setAccent(name)}
                style={{ width: 44, height: 44, alignItems: 'center', justifyContent: 'center' }}
              >
                {/* The gap keeps the ring visible around Graphite, which has the ring's colour. */}
                <View
                  style={{
                    padding: 3,
                    borderRadius: 20,
                    borderWidth: 2,
                    borderColor: selected ? theme.color.ink : 'transparent',
                  }}
                >
                  <View
                    style={{
                      width: 28,
                      height: 28,
                      borderRadius: 14,
                      backgroundColor: color,
                      borderWidth: 1,
                      borderColor: theme.color.border,
                    }}
                  />
                </View>
              </Pressable>
            )
          })}
        </View>
        <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
          {accentName}
          {accentName === DEFAULT_ACCENT ? ' (default)' : ''}
        </Text>
      </Card>

      <Card style={{ gap: 6 }}>
        <Eyebrow>Licence</Eyebrow>
        <SectionTitle>MIT / Apache-2.0</SectionTitle>
        <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
          You may use Neutrafi Remote under either licence. The desktop app has its own licence,
          AGPL-3.0-only.
        </Body>
        <LinkRow label="Open source licences" onPress={() => setLicencesOpen(true)} />
      </Card>

      <Card style={{ gap: 6 }}>
        <Eyebrow>Protocol</Eyebrow>
        <SectionTitle>Local protocol v{PROTOCOL_VERSION}</SectionTitle>
        <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
          Versioned and documented. Direct connection: no cloud relay, no account, no telemetry.
          Pairing tokens are stored on this phone and sent only to your desktop.
        </Body>
        <LinkRow label="Read the protocol" onPress={() => setProtocolOpen(true)} />
      </Card>

      <Card style={{ gap: 10 }}>
        <Eyebrow>Phone log</Eyebrow>
        <SectionTitle>Kept on this phone for 7 days</SectionTitle>
        <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
          One line per event: pairing, connection, survey steps, microphone permission and errors.
          IP addresses, codes, tokens and audio are never written. Nothing leaves the phone until
          you share the file or send it to the desktop.
        </Body>
        <Button
          label="Share log"
          variant="secondary"
          height={44}
          onPress={() => void onShareLog()}
        />
        <Button
          label="Send log to desktop"
          variant="secondary"
          height={44}
          disabled={!canSendLog}
          onPress={() => void onSendLog()}
        />
        {canSendLog ? null : <Meta>{sendLogHint}</Meta>}
        {logStatus ? <Meta>{logStatus}</Meta> : null}
      </Card>

      <Card tone="live" style={{ gap: 6 }}>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
          <Dot color={theme.signal.live} />
          <Text style={{ color: theme.color.ink, fontSize: 14, fontWeight: '600', flexShrink: 1 }}>
            No account · no telemetry
          </Text>
        </View>
        <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
          The phone talks only to your desktop, on your local network or over Tailscale. It never
          processes or uploads desktop audio. App light and dark follow your phone; accent is set
          above.
        </Body>
        <LinkRow label="Privacy policy" role="link" onPress={() => openWebPage(PRIVACY_URL)} />
        <LinkRow label="Support" role="link" onPress={() => openWebPage(SUPPORT_URL)} />
      </Card>

      <Button
        label="Open source licences"
        variant="secondary"
        height={48}
        onPress={() => setLicencesOpen(true)}
      />
      <Meta style={{ textAlign: 'center' }}>
        Neutrafi Remote {APP_VERSION} · local protocol v{PROTOCOL_VERSION}
      </Meta>

      <LicencesSheet visible={licencesOpen} onClose={() => setLicencesOpen(false)} />

      <Modal
        visible={protocolOpen}
        animationType="slide"
        onRequestClose={() => setProtocolOpen(false)}
      >
        <SafeAreaView style={[backdrop(theme), { flex: 1 }]}>
          <ScrollView contentContainerStyle={[column, { padding: 20, gap: 14 }]}>
            <Title style={{ fontSize: 24 }}>Local protocol v{PROTOCOL_VERSION}</Title>
            <Meta>Protocol name neutrafi.remote</Meta>
            <Body style={{ fontSize: 14, lineHeight: 21 }}>
              Pairing is a QR code or manual address entry with the six-digit code. The WebSocket
              transport is TLS with a pinned certificate fingerprint. Messages are JSON with a
              version, request ids and server events.
            </Body>
            <Body muted style={{ fontSize: 13, lineHeight: 20 }}>
              Control covers volume, mute, Neutrafi on or off, hold-to-bypass, profiles, outputs and
              state snapshots. Survey capture is 48 kHz mono f32 in chunks with sequence numbers and
              SHA-256. There is no cloud, account or telemetry path.
            </Body>
            <Card style={{ gap: 6 }}>
              <Eyebrow>Privacy</Eyebrow>
              <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
                Direct connection only. The phone never receives or processes desktop playback audio
                and never uploads captures. Captures travel phone → desktop for the survey only.
              </Body>
            </Card>
            <Button label="Done" height={48} onPress={() => setProtocolOpen(false)} />
          </ScrollView>
        </SafeAreaView>
      </Modal>
    </Screen>
  )
}
