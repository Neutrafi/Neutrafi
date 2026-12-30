package expo.modules.pinnedws

import android.content.Context
import android.util.Size
import android.view.ViewGroup
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.camera.view.PreviewView
import androidx.lifecycle.LifecycleOwner
import expo.modules.kotlin.AppContext
import expo.modules.kotlin.viewevent.EventDispatcher
import expo.modules.kotlin.views.ExpoView
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/**
 * A camera preview that reports the first QR code it reads, once, and then lets the camera go.
 *
 * The camera is bound to the activity's lifecycle, so CameraX closes it while the app is in the
 * background. Leaving the window (scan over or cancelled) unbinds it.
 */
class QrScanView(context: Context, appContext: AppContext) : ExpoView(context, appContext) {
  private val onScanned by EventDispatcher()
  private val onCameraError by EventDispatcher()

  // PreviewView adds its surface after React Native has laid this view out.
  override val shouldUseAndroidLayout = true

  private val previewView = PreviewView(context).apply {
    // A TextureView, so the rounded card around the preview clips it.
    implementationMode = PreviewView.ImplementationMode.COMPATIBLE
  }

  private var opening: Job? = null
  private var release: (() -> Unit)? = null

  init {
    addView(
      previewView,
      LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
    )
  }

  override fun onAttachedToWindow() {
    super.onAttachedToWindow()
    start()
  }

  override fun onDetachedFromWindow() {
    stop()
    super.onDetachedFromWindow()
  }

  private fun start() {
    stop()
    opening = CoroutineScope(Dispatchers.Main).launch {
      try {
        val owner = appContext.currentActivity as? LifecycleOwner
          ?: throw IllegalStateException("The app window is not ready.")
        val provider = ProcessCameraProvider.awaitInstance(context)
        val preview = Preview.Builder().build()
        preview.setSurfaceProvider(previewView.surfaceProvider)
        val analysis = ImageAnalysis.Builder()
          .setResolutionSelector(
            ResolutionSelector.Builder()
              .setResolutionStrategy(
                ResolutionStrategy(
                  Size(1280, 720),
                  ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER
                )
              )
              .build()
          )
          .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
          .build()
        val executor: ExecutorService = Executors.newSingleThreadExecutor()
        val done = AtomicBoolean(false)
        release = {
          done.set(true)
          analysis.clearAnalyzer()
          provider.unbind(preview, analysis)
          executor.shutdown()
        }
        analysis.setAnalyzer(executor) { image ->
          val text = image.use { if (done.get()) null else read(it) }
          if (text != null && done.compareAndSet(false, true)) {
            post {
              stop()
              onScanned(mapOf("data" to text))
            }
          }
        }
        provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
      } catch (error: IllegalStateException) {
        fail(error)
      } catch (error: IllegalArgumentException) {
        // No back camera.
        fail(error)
      }
    }
  }

  private fun read(image: ImageProxy): String? {
    val plane = image.planes[0]
    // The last row of the buffer may stop at the image width.
    val luma = ByteArray(plane.rowStride * image.height)
    plane.buffer.get(luma, 0, minOf(plane.buffer.remaining(), luma.size))
    return decodeQr(luma, plane.rowStride, image.width, image.height)
  }

  private fun fail(error: Exception) {
    stop()
    onCameraError(mapOf("message" to (error.message ?: "The camera could not be opened.")))
  }

  /** Lets the camera go; safe to call twice. */
  fun stop() {
    opening?.cancel()
    opening = null
    release?.invoke()
    release = null
  }
}
