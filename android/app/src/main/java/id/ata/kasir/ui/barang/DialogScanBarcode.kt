package id.ata.kasir.ui.barang

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans

/**
 * Dialog terpadu pemindai barcode (`PR 2`, `ADR-0052`).
 * Kamera ML Kit bundled dan scanner eksternal USB/Bluetooth (mode keyboard HID)
 * sama-sama mengirim **teks mentah** ke `ata-core` tanpa validasi di Kotlin.
 */
@Composable
fun DialogScanBarcode(
    judul: String,
    pesanStatus: String?,
    onKirimBarcodeMentah: (String) -> Unit,
    onTutup: () -> Unit,
) {
    var teksBarcode by remember { mutableStateOf("") }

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
                Text(
                    text = "Arahkan kamera (ML Kit offline) atau tembak dengan scanner eksternal USB/Bluetooth (mode keyboard). Seluruh pembacaan dikirim mentah ke Rust.",
                    fontFamily = PlusJakartaSans,
                    fontSize = 12.sp,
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
                Button(
                    onClick = { onKirimBarcodeMentah(teksBarcode) },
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
