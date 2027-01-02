package id.ata.kasir.ui.barang

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import id.ata.kasir.ui.theme.AtaAmberText
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans

/**
 * Sheet CSV (impor/ekspor), Kode Pemulihan, dan Cadangan terenkripsi (`PR 3`, `ADR-0053`).
 */
@Composable
fun SheetCsvDanCadangan(
    pengingatCadangan: String?,
    hasilCsvEkspor: String?,
    hasilCadanganRingkas: String?,
    pesanError: String?,
    pesanSukses: String?,
    onTutup: () -> Unit,
    onEksporCsv: () -> Unit,
    onImporCsv: (isiCsv: String, pinOwner: String) -> Unit,
    onTerbitkanKode: (pinOwner: String) -> Unit,
    onBuatCadangan: () -> Unit,
    onPulihkanCadangan: (base64Cadangan: String, kodePemulihan: String, pinBaru: String) -> Unit,
) {
    var pinOwner by remember { mutableStateOf("") }
    var isiCsvImpor by remember { mutableStateOf("") }
    var cadanganBase64 by remember { mutableStateOf("") }
    var kodePemulihan by remember { mutableStateOf("") }
    var pinBaru by remember { mutableStateOf("") }

    Dialog(onDismissRequest = onTutup) {
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = Color.White,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 640.dp)
                .testTag("sheet_csv_dan_cadangan"),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier
                    .padding(18.dp)
                    .verticalScroll(rememberScrollState()),
            ) {
                Text(
                    text = "CSV, Kode Pemulihan & Cadangan",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 16.sp,
                    color = AtaInk,
                )

                if (!pengingatCadangan.isNullOrEmpty()) {
                    Text(
                        text = pengingatCadangan,
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 12.sp,
                        color = AtaAmberText,
                        modifier = Modifier.testTag("teks_pengingat_cadangan"),
                    )
                }

                OutlinedTextField(
                    value = pinOwner,
                    onValueChange = { pinOwner = it },
                    label = { Text("PIN Owner (untuk impor & terbitkan kode)") },
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_pin_csv_cadangan"),
                )

                HorizontalDivider(color = AtaBorder)
                Text("Ekspor & Impor CSV", fontWeight = FontWeight.Bold, fontSize = 13.sp, color = AtaInk)
                OutlinedButton(
                    onClick = onEksporCsv,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_ekspor_csv"),
                ) {
                    Text("Ekspor CSV (tanpa harga beli)")
                }
                if (!hasilCsvEkspor.isNullOrEmpty()) {
                    Text(
                        text = hasilCsvEkspor,
                        fontFamily = PlusJakartaSans,
                        fontSize = 10.5.sp,
                        color = AtaSlateMuted,
                        modifier = Modifier.testTag("hasil_ekspor_csv"),
                    )
                }

                OutlinedTextField(
                    value = isiCsvImpor,
                    onValueChange = { isiCsvImpor = it },
                    label = { Text("Isi CSV (modal opsional, langsung terenkripsi)") },
                    minLines = 3,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_impor_csv"),
                )
                Button(
                    onClick = { onImporCsv(isiCsvImpor, pinOwner) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_impor_csv"),
                ) {
                    Text("Impor CSV ke Katalog")
                }

                HorizontalDivider(color = AtaBorder)
                Text("Kode Pemulihan & Cadangan Terenkripsi", fontWeight = FontWeight.Bold, fontSize = 13.sp, color = AtaInk)
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Button(
                        onClick = { onTerbitkanKode(pinOwner) },
                        modifier = Modifier
                            .weight(1f)
                            .testTag("btn_terbitkan_kode_pemulihan"),
                    ) {
                        Text("Terbitkan Kode", fontSize = 12.sp)
                    }
                    OutlinedButton(
                        onClick = onBuatCadangan,
                        modifier = Modifier
                            .weight(1f)
                            .testTag("btn_buat_cadangan"),
                    ) {
                        Text("Cadangkan", fontSize = 12.sp)
                    }
                }
                if (!hasilCadanganRingkas.isNullOrEmpty()) {
                    Text(
                        text = hasilCadanganRingkas,
                        fontFamily = PlusJakartaSans,
                        fontSize = 11.sp,
                        color = AtaEmerald,
                        modifier = Modifier.testTag("hasil_buat_cadangan"),
                    )
                }

                OutlinedTextField(
                    value = cadanganBase64,
                    onValueChange = { cadanganBase64 = it },
                    label = { Text("Data cadangan terenkripsi (ATABKP01)") },
                    minLines = 2,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = kodePemulihan,
                    onValueChange = { kodePemulihan = it },
                    label = { Text("Kode Pemulihan") },
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = pinBaru,
                    onValueChange = { pinBaru = it },
                    label = { Text("PIN Owner Baru") },
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedButton(
                    onClick = { onPulihkanCadangan(cadanganBase64, kodePemulihan, pinBaru) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_pulihkan_cadangan_barang"),
                ) {
                    Text("Pulihkan Cadangan")
                }

                if (!pesanError.isNullOrEmpty()) {
                    Text(pesanError, color = AtaRed, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }
                if (!pesanSukses.isNullOrEmpty()) {
                    Text(pesanSukses, color = AtaEmerald, fontSize = 12.sp, fontFamily = PlusJakartaSans)
                }

                OutlinedButton(
                    onClick = onTutup,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_tutup_csv_cadangan"),
                ) {
                    Text("Tutup")
                }
            }
        }
    }
}
