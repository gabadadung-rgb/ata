package id.ata.kasir.ui.komponen

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans

/**
 * Dialog Lupa PIN dan Pulihkan Cadangan dari Layar Masuk (`PR 3`, bekerja juga di HP kosong).
 * Memakai **pemilih file Android (SAF)** untuk memilih file `.atabkp`, bukan kotak teks mentah.
 */
@Composable
fun DialogPemulihanMasuk(
    tabAwalPulih: Boolean,
    pesanError: String?,
    pesanSukses: String?,
    onResetPin: (kodePemulihan: String, pinBaru: String) -> Unit,
    onPulihkanCadanganBytes: (berkas: ByteArray, kodePemulihan: String) -> Unit,
    onTutup: () -> Unit,
) {
    val context = LocalContext.current
    var tabPulih by remember { mutableStateOf(tabAwalPulih) }
    var kode by remember { mutableStateOf("") }
    var pinBaru by remember { mutableStateOf("") }
    var bytesCadangan by remember { mutableStateOf<ByteArray?>(null) }
    var namaFile by remember { mutableStateOf<String?>(null) }

    val pilihFileCadangan = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri != null) {
            bytesCadangan = runCatching {
                context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            }.getOrNull()
            namaFile = uri.lastPathSegment
        }
    }

    Dialog(onDismissRequest = onTutup) {
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = Color.White,
            modifier = Modifier
                .fillMaxWidth()
                .testTag("dialog_pemulihan_masuk"),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier
                    .padding(18.dp)
                    .verticalScroll(rememberScrollState()),
            ) {
                Text(
                    text = if (tabPulih) "Pulihkan Cadangan (HP Kosong)" else "Lupa PIN (Kode Pemulihan)",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 16.sp,
                    color = AtaInk,
                )
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    OutlinedButton(
                        onClick = { tabPulih = false },
                        modifier = Modifier
                            .weight(1f)
                            .testTag("tab_lupa_pin"),
                    ) {
                        Text("Lupa PIN", fontSize = 12.sp)
                    }
                    OutlinedButton(
                        onClick = { tabPulih = true },
                        modifier = Modifier
                            .weight(1f)
                            .testTag("tab_pulihkan_cadangan"),
                    ) {
                        Text("Pulihkan", fontSize = 12.sp)
                    }
                }

                if (tabPulih) {
                    OutlinedButton(
                        onClick = { pilihFileCadangan.launch(arrayOf("application/octet-stream", "*/*")) },
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("btn_pilih_file_cadangan_masuk"),
                    ) {
                        Text(if (namaFile == null) "Pilih File Cadangan (.atabkp)" else "Ganti File: $namaFile")
                    }
                    Text(
                        text = "Pemulihan hanya diizinkan pada HP kosong. Identitas perangkat baru dibuat otomatis agar nomor urut tidak bentrok.",
                        fontFamily = PlusJakartaSans,
                        fontSize = 11.sp,
                        color = AtaSlateMuted,
                    )
                }

                OutlinedTextField(
                    value = kode,
                    onValueChange = { kode = it },
                    label = { Text("Kode Pemulihan") },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_masuk_kode_pemulihan"),
                )
                if (!tabPulih) {
                    OutlinedTextField(
                        value = pinBaru,
                        onValueChange = { pinBaru = it },
                        label = { Text("PIN Owner Baru") },
                        visualTransformation = PasswordVisualTransformation(),
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("input_masuk_pin_baru"),
                    )
                }

                if (!pesanError.isNullOrEmpty()) {
                    Text(pesanError, color = AtaRed, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }
                if (!pesanSukses.isNullOrEmpty()) {
                    Text(pesanSukses, color = AtaEmerald, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }

                Button(
                    onClick = {
                        if (tabPulih) {
                            val data = bytesCadangan
                            if (data != null) {
                                onPulihkanCadanganBytes(data, kode)
                            }
                        } else {
                            onResetPin(kode, pinBaru)
                        }
                    },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_kirim_pemulihan_masuk"),
                ) {
                    Text(if (tabPulih) "Pulihkan Sekarang" else "Ganti PIN Sekarang")
                }
                OutlinedButton(
                    onClick = onTutup,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_tutup_pemulihan_masuk"),
                ) {
                    Text("Tutup")
                }
            }
        }
    }
}
