package expo.modules.pinnedws

import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer

private val HINTS = mapOf(
  DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
  DecodeHintType.TRY_HARDER to true,
  // A light code on a dark background, as in a dark theme.
  DecodeHintType.ALSO_INVERTED to true,
)

/**
 * The text of the QR code in a luminance plane, or null when there is none. A code reads at
 * any rotation, so the camera's orientation does not matter.
 */
internal fun decodeQr(luma: ByteArray, rowStride: Int, width: Int, height: Int): String? {
  val source = PlanarYUVLuminanceSource(luma, rowStride, height, 0, 0, width, height, false)
  return try {
    MultiFormatReader().decode(BinaryBitmap(HybridBinarizer(source)), HINTS).text
  } catch (_: ReaderException) {
    null
  }
}
