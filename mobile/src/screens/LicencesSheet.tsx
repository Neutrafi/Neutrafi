import { useState } from 'react'
import { FlatList, Modal, Pressable, Text, View } from 'react-native'
import { SafeAreaView } from 'react-native-safe-area-context'

import { backdrop, Body, Button, column, Divider, Meta, Title } from '../components/ui'
import { libraries, type Library } from '../licences'
import { useTheme } from '../theme/ThemeProvider'

function LibraryRow({
  library,
  open,
  onToggle,
}: {
  library: Library
  open: boolean
  onToggle: () => void
}) {
  const { theme } = useTheme()
  const detail = library.version ? `${library.version} · ${library.licence}` : library.licence
  return (
    <View>
      <Pressable
        accessibilityRole="button"
        accessibilityState={{ expanded: open }}
        accessibilityLabel={`${library.name}, ${detail}`}
        onPress={onToggle}
        style={{ minHeight: 48, justifyContent: 'center', paddingVertical: 6 }}
      >
        <Text style={{ color: theme.color.ink, fontSize: 14, fontWeight: '600' }}>
          {library.name}
        </Text>
        <Meta>{detail}</Meta>
      </Pressable>
      {open
        ? library.texts.map((text, index) => (
            <Body key={index} muted style={{ fontSize: 12, lineHeight: 17, paddingBottom: 12 }}>
              {text}
            </Body>
          ))
        : null}
    </View>
  )
}

/** The licence texts of everything in the app; a row opens its text. */
export function LicencesSheet({ visible, onClose }: { visible: boolean; onClose: () => void }) {
  const { theme } = useTheme()
  const [open, setOpen] = useState<string | null>(null)
  return (
    <Modal visible={visible} animationType="slide" onRequestClose={onClose}>
      <SafeAreaView style={[backdrop(theme), { flex: 1 }]}>
        <View style={[column, { padding: 20, paddingBottom: 8, gap: 8 }]}>
          <Title style={{ fontSize: 24 }}>Licences</Title>
          <Meta maxFontSizeMultiplier={2}>
            Neutrafi Remote is MIT OR Apache-2.0. The desktop app has its own licence,
            AGPL-3.0-only. Press a name to read its licence.
          </Meta>
          <Button label="Done" variant="secondary" height={44} onPress={onClose} />
        </View>
        {visible ? (
          <FlatList
            data={libraries()}
            extraData={open}
            keyExtractor={(library) => `${library.name}@${library.version}`}
            contentContainerStyle={[column, { paddingHorizontal: 20, paddingBottom: 24 }]}
            ItemSeparatorComponent={Divider}
            renderItem={({ item }) => {
              const key = `${item.name}@${item.version}`
              return (
                <LibraryRow
                  library={item}
                  open={open === key}
                  onToggle={() => setOpen(open === key ? null : key)}
                />
              )
            }}
          />
        ) : null}
      </SafeAreaView>
    </Modal>
  )
}
