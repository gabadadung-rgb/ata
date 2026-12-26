package id.ata.kasir

import android.Manifest
import android.annotation.SuppressLint
import android.content.pm.PackageManager
import android.util.Size
import android.view.MotionEvent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.OptIn
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ExperimentalGetImage
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.mlkit.vision.barcode.BarcodeScanner
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.ZoomSuggestionOptions
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.common.InputImage
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Dialog pemindai barcode offline memakai CameraX dan ML Kit Barcode Scanning (model bundled).
 *
 * Menggunakan konfigurasi terkuat resmi ML Kit:
 * - Model penuh tertanam di APK (`17.3.0`, 100% offline).
 * - Semua format barcode (`FORMAT_ALL_FORMATS`).
 * - Auto-zoom pintar (`ZoomSuggestionOptions`) untuk barcode kecil/jauh.
 * - Resolusi analisis `1280x720` (tajam dan tetap cepat).
 * - Tombol senter (flash/torch) untuk area minim cahaya dan ketuk-untuk-fokus.
 */
@Composable
internal fun DialogPemindaiKamera(
    onBarcodeTerbaca: (String) -> Unit,
    onTutup: () -> Unit,
) {
    val context = LocalContext.current
    var izinDiberikan by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                PackageManager.PERMISSION_GRANTED,
        )
    }
    var pesanStatus by remember { mutableStateOf<String?>(null) }
    var senterAktif by remember { mutableStateOf(false) }
    var adaSenter by remember { mutableStateOf(false) }

    val pemintaIzin = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission(),
    ) { disetujui ->
        izinDiberikan = disetujui
        if (!disetujui) {
            pesanStatus = "Izin kamera ditolak. Anda tetap bisa mengetik barcode atau memakai scanner."
        }
    }

    LaunchedEffect(Unit) {
        if (!izinDiberikan) {
            pemintaIzin.launch(Manifest.permission.CAMERA)
        }
    }

    Dialog(onDismissRequest = onTutup) {
        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(16.dp),
            color = AtaColors.White,
            border = BorderStroke(1.dp, AtaColors.Border),
        ) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(
                    text = "Pindai barcode dengan kamera",
                    color = AtaColors.Ink,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    text = "Arahkan ke barcode. Auto-zoom aktif, ketuk layar untuk fokus, berjalan offline.",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                )

                if (izinDiberikan) {
                    PratinjauKameraBarcode(
                        senterAktif = senterAktif,
                        onSenterTersedia = { tersedia -> adaSenter = tersedia },
                        onBarcodeTerbaca = onBarcodeTerbaca,
                        onError = { pesan -> pesanStatus = pesan },
                    )
                } else {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(200.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .background(AtaColors.SurfaceSubtle),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = "Menunggu izin kamera...",
                            color = AtaColors.Muted,
                            fontSize = 13.sp,
                        )
                    }
                }

                if (pesanStatus != null) {
                    BannerError(pesanStatus ?: "")
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (izinDiberikan && adaSenter) {
                        OutlinedButton(
                            onClick = { senterAktif = !senterAktif },
                            shape = RoundedCornerShape(12.dp),
                            border = BorderStroke(
                                1.dp,
                                if (senterAktif) AtaColors.Charcoal else AtaColors.BorderStrong,
                            ),
                            modifier = Modifier
                                .weight(1f)
                                .height(48.dp),
                        ) {
                            Text(
                                text = if (senterAktif) "Senter: Nyala" else "Senter: Mati",
                                color = AtaColors.Ink,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Medium,
                            )
                        }
                    }
                    OutlinedButton(
                        onClick = onTutup,
                        shape = RoundedCornerShape(12.dp),
                        border = BorderStroke(1.dp, AtaColors.BorderStrong),
                        modifier = Modifier
                            .weight(1f)
                            .height(48.dp),
                    ) {
                        Text(
                            text = "Tutup",
                            color = AtaColors.Ink,
                            fontSize = 14.sp,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                }
            }
        }
    }
}

@SuppressLint("ClickableViewAccessibility")
@OptIn(ExperimentalGetImage::class)
@Composable
private fun PratinjauKameraBarcode(
    senterAktif: Boolean,
    onSenterTersedia: (Boolean) -> Unit,
    onBarcodeTerbaca: (String) -> Unit,
    onError: (String) -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val sudahTerbaca = remember { AtomicBoolean(false) }
    val kameraRef = remember { AtomicReference<Camera?>(null) }
    val scannerRef = remember { AtomicReference<BarcodeScanner?>(null) }
    val executor = remember { Executors.newSingleThreadExecutor() }
    val previewView = remember {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
            setOnTouchListener { view, event ->
                if (event.action == MotionEvent.ACTION_UP) {
                    val cam = kameraRef.get()
                    if (cam != null) {
                        val point = meteringPointFactory.createPoint(event.x, event.y)
                        val action = FocusMeteringAction.Builder(
                            point,
                            FocusMeteringAction.FLAG_AF or FocusMeteringAction.FLAG_AE,
                        ).setAutoCancelDuration(3, TimeUnit.SECONDS).build()
                        cam.cameraControl.startFocusAndMetering(action)
                    }
                    view.performClick()
                }
                true
            }
        }
    }

    LaunchedEffect(senterAktif) {
        val cam = kameraRef.get() ?: return@LaunchedEffect
        if (cam.cameraInfo.hasFlashUnit()) {
            cam.cameraControl.enableTorch(senterAktif)
        }
    }

    DisposableEffect(lifecycleOwner) {
        val futureProvider = ProcessCameraProvider.getInstance(context)
        val listener = Runnable {
            try {
                val cameraProvider = futureProvider.get()
                val preview = Preview.Builder().build().also {
                    it.surfaceProvider = previewView.surfaceProvider
                }
                val resolusi = ResolutionSelector.Builder()
                    .setResolutionStrategy(
                        ResolutionStrategy(
                            Size(1280, 720),
                            ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER,
                        ),
                    )
                    .build()
                val analisis = ImageAnalysis.Builder()
                    .setResolutionSelector(resolusi)
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()

                cameraProvider.unbindAll()
                val camera = cameraProvider.bindToLifecycle(
                    lifecycleOwner,
                    CameraSelector.DEFAULT_BACK_CAMERA,
                    preview,
                    analisis,
                )
                kameraRef.set(camera)
                onSenterTersedia(camera.cameraInfo.hasFlashUnit())

                val maxZoom = camera.cameraInfo.zoomState.value?.maxZoomRatio ?: 4.0f
                val zoomCallback = ZoomSuggestionOptions.ZoomCallback { zoomRatio ->
                    camera.cameraControl.setZoomRatio(zoomRatio)
                    true
                }
                val opsi = BarcodeScannerOptions.Builder()
                    .setBarcodeFormats(Barcode.FORMAT_ALL_FORMATS)
                    .setZoomSuggestionOptions(
                        ZoomSuggestionOptions.Builder(zoomCallback)
                            .setMaxSupportedZoomRatio(maxZoom)
                            .build(),
                    )
                    .build()
                val scanner = BarcodeScanning.getClient(opsi)
                scannerRef.set(scanner)

                analisis.setAnalyzer(executor) { imageProxy ->
                    val mediaImage = imageProxy.image
                    if (mediaImage == null || sudahTerbaca.get()) {
                        imageProxy.close()
                        return@setAnalyzer
                    }
                    val input = InputImage.fromMediaImage(
                        mediaImage,
                        imageProxy.imageInfo.rotationDegrees,
                    )
                    scanner.process(input)
                        .addOnSuccessListener { daftarBarcode ->
                            val nilai = daftarBarcode
                                .firstOrNull { !it.rawValue.isNullOrBlank() }
                                ?.rawValue
                                ?.trim()
                            if (!nilai.isNullOrEmpty() && sudahTerbaca.compareAndSet(false, true)) {
                                ContextCompat.getMainExecutor(context).execute {
                                    onBarcodeTerbaca(nilai)
                                }
                            }
                        }
                        .addOnCompleteListener {
                            imageProxy.close()
                        }
                }
            } catch (_: Exception) {
                onError("Kamera tidak dapat dibuka di perangkat ini.")
            }
        }
        futureProvider.addListener(listener, ContextCompat.getMainExecutor(context))

        onDispose {
            try {
                kameraRef.get()?.cameraControl?.enableTorch(false)
                if (futureProvider.isDone) {
                    futureProvider.get().unbindAll()
                }
            } catch (_: Exception) {
                // Abaikan bila provider belum siap saat dialog ditutup.
            }
            scannerRef.getAndSet(null)?.close()
            executor.shutdown()
        }
    }

    AndroidView(
        factory = { previewView },
        modifier = Modifier
            .fillMaxWidth()
            .height(260.dp)
            .clip(RoundedCornerShape(12.dp)),
    )
}
