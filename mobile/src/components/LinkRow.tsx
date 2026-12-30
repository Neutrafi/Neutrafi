import { Linking, Pressable, Text } from 'react-native'

import { useTheme } from '../theme/ThemeProvider'

export const PRIVACY_URL = 'https://neutrafi.com/privacy'
export const SUPPORT_URL = 'https://neutrafi.com/support'

/** Opens a page in the browser. */
export function openWebPage(url: string): void {
  void Linking.openURL(url).catch(() => undefined)
}

export function LinkRow({
  label,
  onPress,
  role = 'button',
}: {
  label: string
  onPress: () => void
  /** `link` when it leaves the app. */
  role?: 'button' | 'link'
}) {
  const { theme } = useTheme()
  return (
    <Pressable
      accessibilityRole={role}
      onPress={onPress}
      style={{ minHeight: 44, justifyContent: 'center' }}
    >
      <Text style={{ color: theme.color.accentInk, fontSize: 14, fontWeight: '600' }}>
        {label} →
      </Text>
    </Pressable>
  )
}
