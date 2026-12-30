package id.ata.kasir

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Data satu satuan barang untuk layar latihan PR-4b (uang rupiah bulat, isi perseribu). */
data class SatuanLatihan(
    val nama: String,
    val isiDasar: Long,
    val hargaJualRp: Long,
    val adalahDasar: Boolean,
    val bolehPecahan: Boolean,
    val barcode: String = "",
)

/** Data barang untuk layar latihan PR-4b (tanpa harga beli/setor). */
data class BarangLatihan(
    val nama: String,
    val kode: String,
    val rakUtama: String,
    val rakCadangan: String,
    val barangTitipan: Boolean,
    val pantauKedaluwarsa: Boolean,
    val pengingatHari: Int,
    val satuanList: List<SatuanLatihan>,
)

/**
 * Layar Tambah Barang & Satuan (PR-4f, bahasa awam).
 *
 * Seluruh isian selalu dimulai KOSONG agar barang baru tidak pernah
 * tercampur atau tersimpan ke barang contoh seperti Gula Pasir.
 * Tombol Back dan Tutup meminta konfirmasi jika masih ada isian yang belum disimpan.
 */
@Composable
fun LayarTambahBarang(
    onKembali: () -> Unit,
    onLanjutJual: (BarangLatihan) -> Unit,
    sedangSimpan: Boolean = false,
    pesanGagal: String? = null,
    pesanSukses: String? = null,
    onValidasiSatuanTambahan: ((String, String, String, Boolean) -> Result<SatuanLatihan>)? = null,
    onValidasiFormBarang: ((
        nama: String,
        kode: String,
        rakUtama: String,
        rakCadangan: String,
        titipan: Boolean,
        pantauExp: Boolean,
        teksPengingatHari: String,
        namaDasar: String,
        teksHargaDasar: String,
        bolehPecahanDasar: Boolean,
        satuanTambahan: List<SatuanLatihan>,
    ) -> Result<BarangLatihan>)? = null,
) {
    var nama by remember { mutableStateOf("") }
    var kode by remember { mutableStateOf("") }
    var rakUtama by remember { mutableStateOf("") }
    var rakCadangan by remember { mutableStateOf("") }
    var titipan by remember { mutableStateOf(false) }
    var pantauExp by remember { mutableStateOf(true) }
    var pengingatHari by remember { mutableStateOf("30") }

    // Satuan dasar selalu diisi pengguna dari awal (tidak ada Gula/Kg bawaan).
    var namaDasar by remember { mutableStateOf("") }
    var hargaDasar by remember { mutableStateOf("") }
    var pecahanDasar by remember { mutableStateOf(false) }

    var namaSatuanBaru by remember { mutableStateOf("") }
    var isiSatuanBaru by remember { mutableStateOf("") }
    var hargaSatuanBaru by remember { mutableStateOf("") }
    var pecahanBaru by remember { mutableStateOf(false) }
    var pesanError by remember { mutableStateOf<String?>(null) }
    var tanyaBuangIsian by remember { mutableStateOf(false) }

    val satuanTambahan = remember { mutableStateListOf<SatuanLatihan>() }

    val adaIsianBelumDisimpan = nama.isNotBlank() ||
        kode.isNotBlank() ||
        rakUtama.isNotBlank() ||
        rakCadangan.isNotBlank() ||
        namaDasar.isNotBlank() ||
        hargaDasar.isNotBlank() ||
        namaSatuanBaru.isNotBlank() ||
        isiSatuanBaru.isNotBlank() ||
        hargaSatuanBaru.isNotBlank() ||
        satuanTambahan.isNotEmpty()

    val mintaKembali = {
        if (adaIsianBelumDisimpan && !sedangSimpan) {
            tanyaBuangIsian = true
        } else {
            onKembali()
        }
    }

    BackHandler(enabled = !sedangSimpan) {
        mintaKembali()
    }

    if (tanyaBuangIsian) {
        AlertDialog(
            onDismissRequest = { tanyaBuangIsian = false },
            containerColor = AtaColors.White,
            title = {
                Text(
                    text = "Isian Belum Disimpan",
                    color = AtaColors.Ink,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            },
            text = {
                Text(
                    text = "Jika keluar sekarang, data barang yang sudah Anda ketik akan hilang. Tetap keluar?",
                    color = AtaColors.Muted,
                    fontSize = 14.sp,
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        tanyaBuangIsian = false
                        onKembali()
                    },
                    shape = RoundedCornerShape(10.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = AtaColors.ErrorText),
                ) {
                    Text("Keluar Tanpa Simpan")
                }
            },
            dismissButton = {
                TextButton(onClick = { tanyaBuangIsian = false }) {
                    Text("Tetap di Sini", color = AtaColors.Ink)
                }
            },
        )
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(AtaColors.Background)
            .verticalScroll(rememberScrollState())
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "Tambah Barang & Satuan",
                color = AtaColors.Ink,
                fontSize = 20.sp,
                fontWeight = FontWeight.Bold,
            )
            OutlinedButton(
                onClick = mintaKembali,
                enabled = !sedangSimpan,
                shape = RoundedCornerShape(10.dp),
                border = BorderStroke(1.dp, AtaColors.BorderStrong),
            ) {
                Text("Tutup", color = AtaColors.Ink)
            }
        }

        Text(
            text = "Mode latihan lokal — form dimulai kosong agar barang baru tidak tercampur.",
            color = AtaColors.Muted,
            fontSize = 12.sp,
        )

        Card(
            colors = CardDefaults.cardColors(containerColor = AtaColors.White),
            border = BorderStroke(1.dp, AtaColors.Border),
            shape = RoundedCornerShape(12.dp),
        ) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text("Info Barang", fontWeight = FontWeight.SemiBold, color = AtaColors.Ink)
                OutlinedTextField(
                    value = nama,
                    onValueChange = { nama = it },
                    label = { Text("Nama barang") },
                    placeholder = { Text("Mis. Kapal Api Special Mix") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = kode,
                    onValueChange = { kode = it },
                    label = { Text("Kode barang (SKU)") },
                    placeholder = { Text("Mis. KAPAL-01") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = rakUtama,
                        onValueChange = { rakUtama = it },
                        label = { Text("Rak utama") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = rakCadangan,
                        onValueChange = { rakCadangan = it },
                        label = { Text("Rak cadangan") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("Barang titipan", color = AtaColors.Ink)
                    Switch(checked = titipan, onCheckedChange = { titipan = it })
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("Ingatkan kedaluwarsa", color = AtaColors.Ink)
                    Switch(checked = pantauExp, onCheckedChange = { pantauExp = it })
                }
                if (pantauExp) {
                    OutlinedTextField(
                        value = pengingatHari,
                        onValueChange = { pengingatHari = it.filter(Char::isDigit) },
                        label = { Text("Ingatkan berapa hari sebelum habis?") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }

        Card(
            colors = CardDefaults.cardColors(containerColor = AtaColors.White),
            border = BorderStroke(1.dp, AtaColors.Border),
            shape = RoundedCornerShape(12.dp),
        ) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text("Satuan Dasar (Wajib)", fontWeight = FontWeight.SemiBold, color = AtaColors.Ink)
                Text(
                    text = "Satuan terkecil untuk menghitung stok, misalnya: Sachet, Pcs, Butir, Botol, atau Kg.",
                    color = AtaColors.Muted,
                    fontSize = 12.sp,
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = namaDasar,
                        onValueChange = { namaDasar = it },
                        label = { Text("Nama satuan dasar") },
                        placeholder = { Text("Mis. Sachet") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = hargaDasar,
                        onValueChange = { hargaDasar = it.filter(Char::isDigit) },
                        label = { Text("Harga jual (Rp)") },
                        placeholder = { Text("Mis. 2000") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(AtaColors.SurfaceSubtle, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .padding(end = 8.dp),
                    ) {
                        Text(
                            text = "Boleh pecahan / berat / nominal?",
                            color = AtaColors.Ink,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium,
                        )
                        Text(
                            text = if (pecahanDasar) {
                                "Aktif: bisa ditimbang atau beli per rupiah (mis. 0,25 kg / Rp 5.000)."
                            } else {
                                "Nonaktif: hanya dijual utuh (mis. 1 sachet, 2 botol)."
                            },
                            color = AtaColors.Muted,
                            fontSize = 11.sp,
                        )
                    }
                    Switch(
                        checked = pecahanDasar,
                        onCheckedChange = { pecahanDasar = it },
                    )
                }
            }
        }

        Card(
            colors = CardDefaults.cardColors(containerColor = AtaColors.White),
            border = BorderStroke(1.dp, AtaColors.Border),
            shape = RoundedCornerShape(12.dp),
        ) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("Satuan Lain (Opsional)", fontWeight = FontWeight.SemiBold, color = AtaColors.Ink)
                for ((idx, s) in satuanTambahan.withIndex()) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(AtaColors.SurfaceSubtle, RoundedCornerShape(8.dp))
                            .padding(10.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "${s.nama} (isi ${s.isiDasar})",
                                fontWeight = FontWeight.Medium,
                                color = AtaColors.Ink,
                            )
                            Text(
                                text = "Rp ${formatAngkaId(s.hargaJualRp)} · ${if (s.bolehPecahan) "Boleh pecahan / nominal" else "Harus utuh"}",
                                color = AtaColors.Muted,
                                fontSize = 12.sp,
                            )
                        }
                        OutlinedButton(
                            onClick = { satuanTambahan.removeAt(idx) },
                            shape = RoundedCornerShape(8.dp),
                        ) {
                            Text("Hapus", color = AtaColors.ErrorText, fontSize = 12.sp)
                        }
                    }
                }

                Spacer(modifier = Modifier.height(2.dp))
                Text("Tambah kemasan lain (renceng, pak, dus, karung, dll.)", fontSize = 12.sp, color = AtaColors.Muted)
                OutlinedTextField(
                    value = namaSatuanBaru,
                    onValueChange = { namaSatuanBaru = it },
                    label = { Text("Nama satuan (mis. Renceng / Dus 12)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = isiSatuanBaru,
                        onValueChange = { isiSatuanBaru = it.filter(Char::isDigit) },
                        label = { Text("Isi satuan dasar") },
                        placeholder = { Text("Mis. 10") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = hargaSatuanBaru,
                        onValueChange = { hargaSatuanBaru = it.filter(Char::isDigit) },
                        label = { Text("Harga jual (Rp)") },
                        placeholder = { Text("Mis. 18000") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("Boleh dijual pecahan / berat?", color = AtaColors.Ink)
                    Switch(checked = pecahanBaru, onCheckedChange = { pecahanBaru = it })
                }
                OutlinedButton(
                    enabled = !sedangSimpan && onValidasiSatuanTambahan != null,
                    onClick = {
                        prosesValidasiSatuanTambahan(
                            validator = onValidasiSatuanTambahan,
                            nama = namaSatuanBaru,
                            teksIsi = isiSatuanBaru,
                            teksHarga = hargaSatuanBaru,
                            bolehPecahan = pecahanBaru,
                            onBerhasil = { satuanValid ->
                                satuanTambahan.add(satuanValid)
                                namaSatuanBaru = ""
                                isiSatuanBaru = ""
                                hargaSatuanBaru = ""
                                pecahanBaru = false
                                pesanError = null
                            },
                            onGagal = { pesan -> pesanError = pesan },
                        )
                    },
                    shape = RoundedCornerShape(10.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("+ Tambah Satuan")
                }
            }
        }

        if (pesanError != null || pesanGagal != null) {
            Text(text = pesanGagal ?: pesanError.orEmpty(), color = AtaColors.ErrorText, fontSize = 13.sp)
        }
        if (pesanSukses != null) {
            Text(text = pesanSukses, color = AtaColors.Accent, fontSize = 13.sp, fontWeight = FontWeight.Medium)
        }

        Button(
            enabled = !sedangSimpan && onValidasiFormBarang != null,
            onClick = {
                prosesValidasiFormBarang(
                    validator = onValidasiFormBarang,
                    nama = nama,
                    kode = kode,
                    rakUtama = rakUtama,
                    rakCadangan = rakCadangan,
                    titipan = titipan,
                    pantauExp = pantauExp,
                    teksPengingatHari = pengingatHari,
                    namaDasar = namaDasar,
                    teksHargaDasar = hargaDasar,
                    bolehPecahanDasar = pecahanDasar,
                    satuanTambahan = satuanTambahan.toList(),
                    onBerhasil = { barangValid ->
                        pesanError = null
                        onLanjutJual(barangValid)
                    },
                    onGagal = { pesan -> pesanError = pesan },
                )
            },
            shape = RoundedCornerShape(10.dp),
            colors = ButtonDefaults.buttonColors(containerColor = AtaColors.Accent),
            modifier = Modifier
                .fillMaxWidth()
                .height(48.dp),
        ) {
            Text(
                when {
                    sedangSimpan -> "Menyimpan..."
                    onValidasiFormBarang == null -> "Validasi Belum Siap"
                    else -> "Simpan & Coba Jual"
                },
            )
        }
    }
}

internal const val PESAN_VALIDASI_RUST_TIDAK_TERSEDIA =
    "Validasi dari ata-core belum tersedia. Penyimpanan ditolak."

/**
 * Mengambil isi pesan yang ramah pengguna dari error UniFFI tanpa menampilkan
 * teks mentah seperti `code=...` atau `detail=...`.
 */
internal fun ambilPesanDetailFfi(err: Throwable, bawaan: String): String =
    when (err) {
        is uniffi.ata_ffi.FfiUiException.Kode ->
            err.detail?.trim()?.takeIf { it.isNotEmpty() } ?: bawaan
        else -> bawaan
    }

/** Menjalankan validasi satuan tambahan dari Rust; menolak jika validator tidak tersedia. */
internal fun prosesValidasiSatuanTambahan(
    validator: ((String, String, String, Boolean) -> Result<SatuanLatihan>)?,
    nama: String,
    teksIsi: String,
    teksHarga: String,
    bolehPecahan: Boolean,
    onBerhasil: (SatuanLatihan) -> Unit,
    onGagal: (String) -> Unit,
) {
    if (validator == null) {
        onGagal(PESAN_VALIDASI_RUST_TIDAK_TERSEDIA)
        return
    }
    validator(nama, teksIsi, teksHarga, bolehPecahan)
        .onSuccess(onBerhasil)
        .onFailure { err -> onGagal(ambilPesanDetailFfi(err, "Satuan tambahan belum valid.")) }
}

/** Menjalankan validasi form tambah barang dari Rust; menolak jika validator tidak tersedia. */
internal fun prosesValidasiFormBarang(
    validator: ((
        String,
        String,
        String,
        String,
        Boolean,
        Boolean,
        String,
        String,
        String,
        Boolean,
        List<SatuanLatihan>,
    ) -> Result<BarangLatihan>)?,
    nama: String,
    kode: String,
    rakUtama: String,
    rakCadangan: String,
    titipan: Boolean,
    pantauExp: Boolean,
    teksPengingatHari: String,
    namaDasar: String,
    teksHargaDasar: String,
    bolehPecahanDasar: Boolean,
    satuanTambahan: List<SatuanLatihan>,
    onBerhasil: (BarangLatihan) -> Unit,
    onGagal: (String) -> Unit,
) {
    if (validator == null) {
        onGagal(PESAN_VALIDASI_RUST_TIDAK_TERSEDIA)
        return
    }
    validator(
        nama,
        kode,
        rakUtama,
        rakCadangan,
        titipan,
        pantauExp,
        teksPengingatHari,
        namaDasar,
        teksHargaDasar,
        bolehPecahanDasar,
        satuanTambahan,
    )
        .onSuccess(onBerhasil)
        .onFailure { err -> onGagal(ambilPesanDetailFfi(err, "Data barang belum valid.")) }
}

internal fun formatAngkaId(nilai: Long): String {
    val s = nilai.toString()
    val out = StringBuilder()
    for (i in s.indices) {
        if (i > 0 && (s.length - i) % 3 == 0) out.append('.')
        out.append(s[i])
    }
    return out.toString()
}
