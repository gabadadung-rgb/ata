package id.ata.kasir.ui.barang

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ui.theme.AtaAmberBg
import id.ata.kasir.ui.theme.AtaAmberBorder
import id.ata.kasir.ui.theme.AtaAmberText
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiBarisPratinjauCsvV10

/**
 * Tab **Impor CSV** di dalam modal Tambah Barang (`ata-pos-ultimate-v10.html`):
 * - Unduh template resmi (SAF `CreateDocument`)
 * - Pilih file `.csv` (SAF `OpenDocument`)
 * - Pratinjau per baris dari Rust + centang baris
 * - Konfirmasi impor semua-atau-tidak-sama-sekali (mendukung satuan bertingkat & stok awal).
 */
@Composable
fun TabImporCsvV10(
    templateCsv: String,
    barisPratinjau: List<FfiBarisPratinjauCsvV10>,
    formatRupiah: (Long) -> String,
    onPilihCsvMentah: (String) -> Unit,
    onKonfirmasiImpor: (isiCsv: String, nomorBarisDipilih: List<UInt>) -> Unit,
    onBatalPratinjau: () -> Unit,
) {
    val context = LocalContext.current
    var isiCsvAktif by remember { mutableStateOf("") }
    var konfirmasiDiceklis by remember { mutableStateOf(false) }
    val barisTercentang = remember { mutableStateMapOf<UInt, Boolean>() }

    val simpanTemplate = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.CreateDocument("text/csv"),
    ) { uri ->
        if (uri != null) {
            runCatching {
                context.contentResolver.openOutputStream(uri)?.bufferedWriter()?.use {
                    it.write(templateCsv)
                }
            }
        }
    }

    val pilihFileCsv = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri != null) {
            val isi = runCatching {
                context.contentResolver.openInputStream(uri)?.bufferedReader()?.use { it.readText() }
            }.getOrNull()
            if (!isi.isNullOrEmpty()) {
                isiCsvAktif = isi
                barisTercentang.clear()
                konfirmasiDiceklis = false
                onPilihCsvMentah(isi)
            }
        }
    }

    Column(
        verticalArrangement = Arrangement.spacedBy(10.dp),
        modifier = Modifier
            .fillMaxWidth()
            .testTag("panel_impor_csv_v10"),
    ) {
        Surface(
            shape = RoundedCornerShape(12.dp),
            color = Color(0xFFF8FAFC),
            border = BorderStroke(1.dp, AtaBorder),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(6.dp),
                modifier = Modifier.padding(12.dp),
            ) {
                Row(
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        text = "Format Kolom CSV",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Bold,
                        fontSize = 12.5.sp,
                        color = AtaInk,
                    )
                    OutlinedButton(
                        onClick = { simpanTemplate.launch("template-barang-ata.csv") },
                        modifier = Modifier.testTag("btn_unduh_template_csv"),
                    ) {
                        Text("Unduh Template", fontSize = 11.sp)
                    }
                }
                Text(
                    text = "Mendukung satuan bertingkat, stok awal, dan Expired Awal. Seluruh pemeriksaan dilakukan offline oleh Rust.",
                    fontFamily = PlusJakartaSans,
                    fontSize = 11.sp,
                    color = AtaSlateMuted,
                )
            }
        }

        OutlinedButton(
            onClick = { pilihFileCsv.launch(arrayOf("text/csv", "text/plain", "*/*")) },
            modifier = Modifier
                .fillMaxWidth()
                .testTag("btn_pilih_file_csv_v10"),
        ) {
            Text("Pilih file .csv")
        }

        if (barisPratinjau.isNotEmpty()) {
            Row(
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(
                    text = "Pratinjau (${barisPratinjau.size} baris)",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 12.5.sp,
                    color = AtaInk,
                )
                OutlinedButton(
                    onClick = {
                        isiCsvAktif = ""
                        barisTercentang.clear()
                        konfirmasiDiceklis = false
                        onBatalPratinjau()
                    },
                ) {
                    Text("Batal / Ganti", fontSize = 11.sp)
                }
            }

            barisPratinjau.forEach { b ->
                val aktifCek = barisTercentang[b.nomorBaris] ?: b.valid
                Surface(
                    shape = RoundedCornerShape(10.dp),
                    color = Color.White,
                    border = BorderStroke(1.dp, if (b.valid) AtaBorder else AtaRed),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        modifier = Modifier.padding(8.dp),
                    ) {
                        Checkbox(
                            checked = aktifCek,
                            onCheckedChange = { barisTercentang[b.nomorBaris] = it },
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "${b.nama} (${b.satuanDasar}) · Rp ${formatRupiah(b.hargaEceranRp)}",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 12.sp,
                                color = AtaInk,
                            )
                            Text(
                                text = b.pesanStatus,
                                fontFamily = PlusJakartaSans,
                                fontSize = 10.5.sp,
                                color = if (b.valid) AtaEmerald else AtaRed,
                            )
                        }
                    }
                }
            }

            Surface(
                shape = RoundedCornerShape(10.dp),
                color = AtaAmberBg,
                border = BorderStroke(1.dp, AtaAmberBorder),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.padding(8.dp),
                ) {
                    Checkbox(
                        checked = konfirmasiDiceklis,
                        onCheckedChange = { konfirmasiDiceklis = it },
                        modifier = Modifier.testTag("cek_konfirmasi_csv"),
                    )
                    Text(
                        text = "Saya sudah cek preview dan siap memasukkan ke katalog & stok.",
                        fontFamily = PlusJakartaSans,
                        fontSize = 11.5.sp,
                        color = AtaAmberText,
                    )
                }
            }

            Button(
                enabled = konfirmasiDiceklis,
                onClick = {
                    val dipilih = barisPratinjau
                        .filter { barisTercentang[it.nomorBaris] ?: it.valid }
                        .map { it.nomorBaris }
                    onKonfirmasiImpor(isiCsvAktif, dipilih)
                },
                modifier = Modifier
                    .fillMaxWidth()
                    .testTag("btn_konfirmasi_impor_csv"),
            ) {
                Text("Konfirmasi Impor")
            }
        }
    }
}
