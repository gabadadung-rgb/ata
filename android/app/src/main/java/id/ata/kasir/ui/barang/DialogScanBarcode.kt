package id.ata.kasir.ui.barang

import android.Manifest
import android.content.pm.PackageManager
import android.media.AudioManager
import android.media.ToneGenerator
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.core.content.ContextCompat
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.common.InputImage
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import java.util.concurrent.Executors

/**
 * Dialog terpadu pemindai barcode nyata (`PR 2`, `ADR-0052`):
 * - **Kamera CameraX + ML Kit bundled offline** (izin runtime, pratinjau langsung, senter, bunyi beep).
 * - **Scanner eksternal USB/Bluetooth (mode keyboard HID)** dan input mentah.
 * Seluruh validasi dan pencarian barcode dilakukan di `ata-core`.
 */
@Composable
fun DialogScanBarcode(
    judul: String,
    pesanStatus: String?,
    onKirimBarcodeMentah: (String) -> Unit,
    onBukaBarangSudahAda: (() -> Unit)? = null,
    onTutup: () -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    var teksBarcode by remember { mutableStateOf("") }
    var senterAktif by remember { mutableStateOf(false) }
    var kameraRef by remember { mutableStateOf<Camera?>(null) }
    var izinKamera by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                PackageManager.PERMISSION_GRANTED,
        )
    }
    var sudahBunyi by remember { mutableStateOf(false) }

    val mintaIzin = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission(),
    ) { diberikan ->
        izinKamera = diberikan
    }

    val pemutarBunyi = remember {
        runCatching { ToneGenerator(AudioManager.STREAM_NOTIFICATION, 80) }.getOrNull()
    }
    DisposableEffect(Unit) {
        onDispose {
            runCatching { pemutarBunyi?.release() }
        }
    }

    Dialog(onDismissRequest = onTutup) {
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = Color.White,
            modifier = Modifier
                .fillMaxWidth()
                .testTag("dialog_scan_barcode"),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier.padding(18.dp),
            ) {
                Text(
                    text = judul,
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 16.sp,
                    color = AtaInk,
                )

                if (izinKamera) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(170.dp)
                            .testTag("preview_kamera_barcode"),
                    ) {
                        AndroidView(
                            factory = { ctx ->
                                val previewView = PreviewView(ctx)
                                val executor = Executors.newSingleThreadExecutor()
                                val scanner = BarcodeScanning.getClient()
                                val future = ProcessCameraProvider.getInstance(ctx)
                                future.addListener({
                                    val provider = runCatching { future.get() }.getOrNull() ?: return@addListener
                                    val preview = Preview.Builder().build().also {
                                        it.setSurfaceProvider(previewView.surfaceProvider)
                                    }
                                    val analisis = ImageAnalysis.Builder()
                                        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                                        .build()
                                    analisis.setAnalyzer(executor) { proxy ->
                                        val img = proxy.image
                                        if (img != null && !sudahBunyi) {
                                            val input = InputImage.fromMediaImage(img, proxy.imageInfo.rotationDegrees)
                                            scanner.process(input)
                                                .addOnSuccessListener { list ->
                                                    val raw = list.firstOrNull()?.rawValue
                                                    if (!raw.isNullOrEmpty() && !sudahBunyi) {
                                                        sudahBunyi = true
                                                        runCatching {
                                                            pemutarBunyi?.startTone(ToneGenerator.TONE_PROP_BEEP, 120)
                                                        }
                                                        teksBarcode = raw
                                                        onKirimBarcodeMentah(raw)
                                                    }
                                                }
                                                .addOnCompleteListener { proxy.close() }
                                        } else {
                                            proxy.close()
                                        }
                                    }
                                    runCatching {
                                        provider.unbindAll()
                                        kameraRef = provider.bindToLifecycle(
                                            lifecycleOwner,
                                            CameraSelector.DEFAULT_BACK_CAMERA,
                                            preview,
                                            analisis,
                                        )
                                    }
                                }, ContextCompat.getMainExecutor(ctx))
                                previewView
                            },
                            modifier = Modifier.fillMaxSize(),
                        )
                    }
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        OutlinedButton(
                            onClick = {
                                val baru = !senterAktif
                                senterAktif = baru
                                runCatching { kameraRef?.cameraControl?.enableTorch(baru) }
                            },
                            modifier = Modifier
                                .weight(1f)
                                .testTag("btn_senter_barcode"),
                        ) {
                            Text(if (senterAktif) "Senter: ON" else "Senter: OFF", fontSize = 12.sp)
                        }
                        OutlinedButton(
                            onClick = { sudahBunyi = false },
                            modifier = Modifier.weight(1f),
                        ) {
                            Text("Pindai Ulang", fontSize = 12.sp)
                        }
                    }
                } else {
                    OutlinedButton(
                        onClick = { mintaIzin.launch(Manifest.permission.CAMERA) },
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("btn_izin_kamera_barcode"),
                    ) {
                        Text("Izinkan Kamera untuk Scan Langsung")
                    }
                }

                Text(
                    text = "Arahkan kamera (ML Kit offline) atau tembak dengan scanner eksternal USB/Bluetooth (mode keyboard).",
                    fontFamily = PlusJakartaSans,
                    fontSize = 11.5.sp,
                    color = AtaSlateMuted,
                )
                OutlinedTextField(
                    value = teksBarcode,
                    onValueChange = { teksBarcode = it },
                    label = { Text("Hasil scanner / barcode mentah") },
                    singleLine = true,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_barcode_scan_mentah"),
                )
                if (!pesanStatus.isNullOrEmpty()) {
                    Text(
                        text = pesanStatus,
                        fontFamily = PlusJakartaSans,
                        fontSize = 12.sp,
                        color = AtaInk,
                        modifier = Modifier.testTag("status_scan_barcode"),
                    )
                }
                if (onBukaBarangSudahAda != null) {
                    OutlinedButton(
                        onClick = onBukaBarangSudahAda,
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("btn_buka_barang_terdeteksi"),
                    ) {
                        Text("Buka Barang Ini")
                    }
                }
                Button(
                    onClick = {
                        runCatching {
                            pemutarBunyi?.startTone(ToneGenerator.TONE_PROP_BEEP, 120)
                        }
                        onKirimBarcodeMentah(teksBarcode)
                    },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_kirim_barcode_scan"),
                ) {
                    Text("Gunakan Barcode")
                }
                OutlinedButton(
                    onClick = onTutup,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_tutup_scan_barcode"),
                ) {
                    Text("Tutup")
                }
            }
        }
    }
}
