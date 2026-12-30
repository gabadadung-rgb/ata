package id.ata.kasir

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
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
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
 * Layar Tambah Barang & Satuan (PR-4b, bahasa awam).
 *
 * Hanya tersedia di Mode Latihan APK debug agar bisa dicoba di HP tanpa server.
 * Tidak memiliki kolom harga beli/harga setor.
 */
@Composable
fun LayarTambahBarang(
    onKembali: () -> Unit,
    onLanjutJual: (BarangLatihan) -> Unit,
    sedangSimpan: Boolean = false,
    pesanGagal: String? = null,
    pesanSukses: String? = null,
) {
    var nama by remember { mutableStateOf("Gula Pasir") }
    var kode by remember { mutableStateOf("GULA-01") }
    var rakUtama by remember { mutableStateOf("Rak A1") }
    var rakCadangan by remember { mutableStateOf("Gudang B1") }
    var titipan by remember { mutableStateOf(false) }
    var pantauExp by remember { mutableStateOf(true) }
    var pengingatHari by remember { mutableStateOf("30") }

    var namaSatuanBaru by remember { mutableStateOf("") }
    var isiSatuanBaru by remember { mutableStateOf("6") }
    var hargaSatuanBaru by remember { mutableStateOf("") }
    var pecahanBaru by remember { mutableStateOf(false) }
    var pesanError by remember { mutableStateOf<String?>(null) }

    val daftarSatuan = remember {
        mutableStateListOf(
            SatuanLatihan(
                nama = "Kg",
                isiDasar = 1L,
                hargaJualRp = 18_000L,
                adalahDasar = true,
                bolehPecahan = true,
            ),
            SatuanLatihan(
                nama = "Karung 25kg",
                isiDasar = 25L,
                hargaJualRp = 440_000L,
                adalahDasar = false,
                bolehPecahan = false,
            ),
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
                onClick = onKembali,
                shape = RoundedCornerShape(10.dp),
                border = BorderStroke(1.dp, AtaColors.BorderStrong),
            ) {
                Text("Tutup", color = AtaColors.Ink)
            }
        }

        Text(
            text = "Mode latihan lokal — data belum dikirim ke server.",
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
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = kode,
                    onValueChange = { kode = it },
                    label = { Text("Kode barang (SKU)") },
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
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("Satuan Jual", fontWeight = FontWeight.SemiBold, color = AtaColors.Ink)
                daftarSatuan.forEachIndexed { idx, s ->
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
                                text = if (s.adalahDasar) "${s.nama} (Satuan Dasar)" else "${s.nama} (isi ${s.isiDasar})",
                                fontWeight = FontWeight.Medium,
                                color = AtaColors.Ink,
                            )
                            Text(
                                text = "Rp ${formatAngkaId(s.hargaJualRp)} · ${if (s.bolehPecahan) "Boleh pecahan / nominal" else "Harus utuh"}",
                                color = AtaColors.Muted,
                                fontSize = 12.sp,
                            )
                        }
                        if (!s.adalahDasar) {
                            OutlinedButton(
                                onClick = { daftarSatuan.removeAt(idx) },
                                shape = RoundedCornerShape(8.dp),
                            ) {
                                Text("Hapus", color = AtaColors.ErrorText, fontSize = 12.sp)
                            }
                        } else {
                            Switch(
                                checked = s.bolehPecahan,
                                onCheckedChange = { baru ->
                                    daftarSatuan[idx] = s.copy(bolehPecahan = baru)
                                },
                            )
                        }
                    }
                }

                Spacer(modifier = Modifier.height(4.dp))
                Text("Tambah ukuran dus / satuan lain", fontSize = 13.sp, color = AtaColors.Muted)
                OutlinedTextField(
                    value = namaSatuanBaru,
                    onValueChange = { namaSatuanBaru = it },
                    label = { Text("Nama satuan (mis. Dus 12)") },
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
                        label = { Text("Isi per satuan") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = hargaSatuanBaru,
                        onValueChange = { hargaSatuanBaru = it.filter(Char::isDigit) },
                        label = { Text("Harga jual (Rp)") },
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
                    onClick = {
                        val n = namaSatuanBaru.trim()
                        val isi = isiSatuanBaru.toLongOrNull() ?: 0L
                        val harga = hargaSatuanBaru.toLongOrNull() ?: 0L
                        when {
                            n.isEmpty() -> pesanError = "Nama satuan belum diisi."
                            isi <= 0L -> pesanError = "Isi per satuan harus lebih dari 0."
                            harga <= 0L -> pesanError = "Harga jual harus lebih dari Rp 0."
                            else -> {
                                daftarSatuan.add(
                                    SatuanLatihan(
                                        nama = n,
                                        isiDasar = isi,
                                        hargaJualRp = harga,
                                        adalahDasar = false,
                                        bolehPecahan = pecahanBaru,
                                    ),
                                )
                                namaSatuanBaru = ""
                                hargaSatuanBaru = ""
                                pecahanBaru = false
                                pesanError = null
                            }
                        }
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
            enabled = !sedangSimpan,
            onClick = {
                val n = nama.trim()
                val k = kode.trim()
                val hari = pengingatHari.toIntOrNull() ?: 30
                val gabungan = "$n $k $rakUtama $rakCadangan".lowercase()
                when {
                    n.isEmpty() || k.isEmpty() -> {
                        pesanError = "Nama barang dan kode barang wajib diisi."
                    }
                    gabungan.contains("harga_beli") || gabungan.contains("harga_setor") -> {
                        pesanError = "Tidak boleh memasukkan harga beli atau harga setor di sini."
                    }
                    daftarSatuan.count { it.adalahDasar } != 1 -> {
                        pesanError = "Harus ada tepat satu satuan dasar."
                    }
                    hari < 0 || hari > 3650 -> {
                        pesanError = "Pengingat kedaluwarsa harus antara 0 sampai 3650 hari."
                    }
                    else -> {
                        pesanError = null
                        onLanjutJual(
                            BarangLatihan(
                                nama = n,
                                kode = k,
                                rakUtama = rakUtama.trim(),
                                rakCadangan = rakCadangan.trim(),
                                barangTitipan = titipan,
                                pantauKedaluwarsa = pantauExp,
                                pengingatHari = hari,
                                satuanList = daftarSatuan.toList(),
                            ),
                        )
                    }
                }
            },
            shape = RoundedCornerShape(10.dp),
            colors = ButtonDefaults.buttonColors(containerColor = AtaColors.Accent),
            modifier = Modifier.fillMaxWidth().height(48.dp),
        ) {
            Text(if (sedangSimpan) "Menyimpan..." else "Simpan & Coba Jual")
        }
    }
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
