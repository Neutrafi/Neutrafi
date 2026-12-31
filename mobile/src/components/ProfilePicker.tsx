import { Modal, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native'
import { useSafeAreaInsets } from 'react-native-safe-area-context'

import { useTheme } from '../theme/ThemeProvider'
import { alpha } from '../theme/tokens'
import { Body, column, Dot, glass, MAX_SCALE, Meta, rimColor, SectionTitle } from './ui'

export interface PickerRow {
  id: string
  name: string
  detail: string
  active: boolean
}

export function ProfilePicker({
  visible,
  title,
  subtitle,
  rows,
  onSelect,
  onClose,
  disabled = false,
}: {
  visible: boolean
  title: string
  subtitle?: string
  rows: PickerRow[]
  onSelect: (id: string) => void
  onClose: () => void
  disabled?: boolean
}) {
  const { theme } = useTheme()
  const insets = useSafeAreaInsets()
  return (
    <Modal visible={visible} transparent animationType="fade" onRequestClose={onClose}>
      <View style={[styles.screen, { paddingTop: insets.top }]}>
        {/* Beside the sheet, not around it: a screen reader sees nothing inside a button. */}
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Close"
          style={[StyleSheet.absoluteFill, { backgroundColor: theme.color.scrim }]}
          onPress={onClose}
        />
        <View style={styles.column}>
          <View
            style={[
              glass(theme.glass.bar, theme.radius.sheet),
              styles.sheet,
              { marginBottom: Math.max(insets.bottom, 8) },
            ]}
          >
            <View
              style={{
                width: 38,
                height: 5,
                borderRadius: 2.5,
                backgroundColor: theme.color.borderStrong,
                alignSelf: 'center',
                marginBottom: 14,
              }}
            />
            <ScrollView style={styles.list} contentContainerStyle={styles.listContent}>
              <SectionTitle>{title}</SectionTitle>
              {subtitle ? (
                <Meta maxFontSizeMultiplier={2} style={{ marginTop: 4, marginBottom: 10 }}>
                  {subtitle}
                </Meta>
              ) : null}
              {rows.map((row) => {
                const active = row.active
                return (
                  <Pressable
                    key={row.id}
                    accessibilityRole="button"
                    accessibilityLabel={`Use ${row.name}`}
                    accessibilityState={{ selected: active, disabled }}
                    disabled={disabled}
                    onPress={() => {
                      if (disabled) return
                      onSelect(row.id)
                      onClose()
                    }}
                    style={[
                      {
                        minHeight: 56,
                        paddingHorizontal: 14,
                        paddingVertical: 8,
                        flexDirection: 'row',
                        alignItems: 'center',
                        gap: 12,
                        marginTop: 6,
                        opacity: disabled ? 0.45 : 1,
                      },
                      active
                        ? [
                            glass(theme.glass.control, 28),
                            rimColor(theme.color.accent),
                            {
                              boxShadow: `${theme.glass.control.shadow}, 0px 4px 18px ${alpha(theme.color.accent, 0.22 * theme.glowK)}`,
                            },
                          ]
                        : { borderRadius: 28 },
                    ]}
                  >
                    <Dot color={active ? theme.color.accent : theme.color.border} size={8} />
                    <View style={{ flex: 1 }}>
                      <Body style={{ fontWeight: '500' }}>{row.name}</Body>
                      <Meta maxFontSizeMultiplier={2}>{row.detail}</Meta>
                    </View>
                    {active ? (
                      <Meta
                        maxFontSizeMultiplier={MAX_SCALE.heading}
                        style={{ color: theme.color.accentInk, fontWeight: '600' }}
                      >
                        Active
                      </Meta>
                    ) : null}
                  </Pressable>
                )
              })}
            </ScrollView>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Cancel"
              onPress={onClose}
              style={[
                glass(theme.glass.control, theme.radius.full),
                { minHeight: 48, alignItems: 'center', justifyContent: 'center' },
              ]}
            >
              <Text
                maxFontSizeMultiplier={MAX_SCALE.control}
                style={{ color: theme.color.ink, fontWeight: '600', fontSize: 15 }}
              >
                Cancel
              </Text>
            </Pressable>
          </View>
        </View>
      </View>
    </Modal>
  )
}

const styles = StyleSheet.create({
  screen: {
    flex: 1,
    justifyContent: 'flex-end',
  },
  column: {
    ...column,
    flexShrink: 1,
  },
  sheet: {
    flexShrink: 1,
    margin: 8,
    padding: 20,
    paddingBottom: 24,
  },
  // Full sheet width, so the glow of the active row is not clipped.
  list: {
    flexGrow: 0,
    marginHorizontal: -20,
  },
  listContent: {
    paddingHorizontal: 20,
    paddingBottom: 14,
  },
})
