package expo.modules.pinnedws

import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QrDecoderTest {
  private val text = "neutrafi://pair?v=1&host=192.168.1.24&port=47931&fp=sha256:${"9f".repeat(32)}&token=abc"
  private val size = 400
  private val stride = 416

  /** A luminance plane with row padding, as a camera delivers it. */
  private fun plane(dark: (x: Int, y: Int) -> Boolean, inverted: Boolean = false): ByteArray {
    val luma = ByteArray(stride * size)
    for (y in 0 until size) {
      for (x in 0 until size) {
        luma[y * stride + x] = if (dark(x, y) != inverted) 20 else 235.toByte()
      }
    }
    return luma
  }

  private val code = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size)

  @Test
  fun readsAnUprightRotatedAndInvertedCode() {
    assertEquals(text, decodeQr(plane({ x, y -> code[x, y] }), stride, size, size))
    assertEquals(text, decodeQr(plane({ x, y -> code[y, size - 1 - x] }), stride, size, size))
    assertEquals(text, decodeQr(plane({ x, y -> code[size - 1 - x, size - 1 - y] }), stride, size, size))
    assertEquals(text, decodeQr(plane({ x, y -> code[x, y] }, inverted = true), stride, size, size))
  }

  @Test
  fun readsNothingFromABlankPicture() {
    assertNull(decodeQr(plane({ _, _ -> false }), stride, size, size))
  }
}
