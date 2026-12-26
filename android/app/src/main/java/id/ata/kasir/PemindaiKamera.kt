package id.ata.kasir

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.OptIn
import androidx.camera.core.CameraSelector
import androidx.camera.core.ExperimentalGetImage
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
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
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.common.InputImage
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Dialog pemindai barcode offline memakai CameraX dan ML Kit Barcode Scanning (model bundled).
 *
 * Begitu satu barcode terbaca, kamera langsung ditutup dan nilai mentah diteruskan ke `ata-core`.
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
                    text = "Arahkan kamera ke barcode barang. Proses berjalan offline di HP.",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                )

                if (izinDiberikan) {
                    PratinjauKameraBarcode(
                        onBarcodeTerbaca = onBarcodeTerbaca,
                        onError = { pesan -> pesanStatus = pesan },
                    )
                } else {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(180.dp)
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

                TombolSekunder(
                    teks = "Tutup",
                    enabled = true,
                    onClick = onTutup,
                )
            }
        }
    }
}

@OptIn(ExperimentalGetImage::class)
@Composable
private fun PratinjauKameraBarcode(
    onBarcodeTerbaca: (String) -> Unit,
    onError: (String) -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val sudahTerbaca = remember { AtomicBoolean(false) }
    val executor = remember { Executors.newSingleThreadExecutor() }
    val scanner = remember { BarcodeScanning.getClient() }
    val previewView = remember {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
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
                val analisis = ImageAnalysis.Builder()
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()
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

                cameraProvider.unbindAll()
                cameraProvider.bindToLifecycle(
                    lifecycleOwner,
                    CameraSelector.DEFAULT_BACK_CAMERA,
                    preview,
                    analisis,
                )
            } catch (_: Exception) {
                onError("Kamera tidak dapat dibuka di perangkat ini.")
            }
        }
        futureProvider.addListener(listener, ContextCompat.getMainExecutor(context))

        onDispose {
            try {
                if (futureProvider.isDone) {
                    futureProvider.get().unbindAll()
                }
            } catch (_: Exception) {
                // Abaikan bila provider belum siap saat dialog ditutup.
            }
            scanner.close()
            executor.shutdown()
        }
    }

    AndroidView(
        factory = { previewView },
        modifier = Modifier
            .fillMaxWidth()
            .height(240.dp)
            .clip(RoundedCornerShape(12.dp)),
    )
}
