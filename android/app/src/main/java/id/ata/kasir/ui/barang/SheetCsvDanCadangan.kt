package id.ata.kasir.ui.barang

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.ui.platform.LocalContext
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
 * Sheet CSV (impor/ekspor), Kode Pemulihan, dan Cadangan penuh `ATABKP02` (`PR 3`, `ADR-0053`).
 * Memakai **pemilih file Android (SAF)** untuk CSV dan file cadangan, bukan kotak teks mentah.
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
    onBuatCadangan: (pinOwner: String) -> ByteArray?,
    onPulihkanCadanganBytes: (berkas: ByteArray, kodePemulihan: String) -> Unit,
) {
    val context = LocalContext.current
    var pinOwner by remember { mutableStateOf("") }
    var kodePemulihan by remember { mutableStateOf("") }
    var namaFileDipilih by remember { mutableStateOf<String?>(null) }
    var cadanganTertunda by remember { mutableStateOf<ByteArray?>(null) }

    val pilihFileImporCsv = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri != null) {
            val isi = runCatching {
                context.contentResolver.openInputStream(uri)?.bufferedReader()?.use { it.readText() }
            }.getOrNull()
            if (!isi.isNullOrEmpty()) {
                namaFileDipilih = uri.lastPathSegment
                onImporCsv(isi, pinOwner)
            }
        }
    }

    val simpanFileEksporCsv = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.CreateDocument("text/csv"),
    ) { uri ->
        val teks = hasilCsvEkspor
        if (uri != null && !teks.isNullOrEmpty()) {
            runCatching {
                context.contentResolver.openOutputStream(uri)?.bufferedWriter()?.use {
                    it.write(teks)
                }
            }
        }
    }

    val simpanFileCadangan = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.CreateDocument("application/octet-stream"),
    ) { uri ->
        val blob = cadanganTertunda
        if (uri != null && blob != null) {
            runCatching {
                context.contentResolver.openOutputStream(uri)?.use { it.write(blob) }
            }
            cadanganTertunda = null
        }
    }

    val pilihFilePulihCadangan = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri != null) {
            val bytes = runCatching {
                context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            }.getOrNull()
            if (bytes != null) {
                namaFileDipilih = uri.lastPathSegment
                onPulihkanCadanganBytes(bytes, kodePemulihan)
            }
        }
    }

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
                    label = { Text("PIN Owner (wajib untuk impor, kode & cadangan)") },
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("input_pin_csv_cadangan"),
                )

                HorizontalDivider(color = AtaBorder)
                Text("Ekspor & Impor CSV", fontWeight = FontWeight.Bold, fontSize = 13.sp, color = AtaInk)
                OutlinedButton(
                    onClick = {
                        onEksporCsv()
                    },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_ekspor_csv"),
                ) {
                    Text("Buat Ekspor CSV (tanpa modal)")
                }
                if (!hasilCsvEkspor.isNullOrEmpty()) {
                    OutlinedButton(
                        onClick = { simpanFileEksporCsv.launch("katalog-ata.csv") },
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("btn_simpan_file_csv"),
                    ) {
                        Text("Simpan File CSV ke Penyimpanan")
                    }
                    Text(
                        text = "CSV siap disimpan (${hasilCsvEkspor.length} karakter).",
                        fontFamily = PlusJakartaSans,
                        fontSize = 11.sp,
                        color = AtaSlateMuted,
                        modifier = Modifier.testTag("hasil_ekspor_csv"),
                    )
                }
                Button(
                    onClick = { pilihFileImporCsv.launch(arrayOf("text/csv", "text/plain", "*/*")) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_impor_csv"),
                ) {
                    Text("Pilih File CSV untuk Impor")
                }

                HorizontalDivider(color = AtaBorder)
                Text("Kode Pemulihan & Cadangan Penuh (ATABKP02)", fontWeight = FontWeight.Bold, fontSize = 13.sp, color = AtaInk)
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
                        onClick = {
                            val blob = onBuatCadangan(pinOwner)
                            if (blob != null) {
                                cadanganTertunda = blob
                                simpanFileCadangan.launch("cadangan-ata.atabkp")
                            }
                        },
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
                    value = kodePemulihan,
                    onValueChange = { kodePemulihan = it },
                    label = { Text("Kode Pemulihan (untuk buka cadangan)") },
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedButton(
                    onClick = { pilihFilePulihCadangan.launch(arrayOf("application/octet-stream", "*/*")) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("btn_pulihkan_cadangan_barang"),
                ) {
                    Text("Pilih File Cadangan (.atabkp)")
                }

                if (!namaFileDipilih.isNullOrEmpty()) {
                    Text(
                        text = "File dipilih: $namaFileDipilih",
                        fontSize = 11.sp,
                        color = AtaSlateMuted,
                    )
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
