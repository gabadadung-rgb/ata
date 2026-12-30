package id.ata.kasir

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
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
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Mode penjualan satuan pada layar latihan PR-4b. */
enum class ModeJualSatuan {
    UTUH,
    BERAT,
    NOMINAL,
}

/**
 * Pembagian bulat setengah menjauh dari nol (tanpa float, sama dengan `ata-core` ADR-0043).
 */
internal fun bagiBulatHalfAwayFromZero(pembilang: Long, penyebut: Long): Long {
    if (penyebut <= 0L) return 0L
    val negatif = pembilang < 0L
    val absNum = kotlin.math.abs(pembilang)
    var hasil = absNum / penyebut
    val sisa = absNum % penyebut
    if (sisa >= penyebut - sisa) {
        hasil += 1L
    }
    return if (negatif) -hasil else hasil
}

/**
 * Layar Jual per Biji / Berat / Nominal (PR-4b, bahasa awam).
 *
 * Contoh bawaan: Gula Pasir Rp 18.000/kg, beli Rp 5.000 = 278 gram (total terkunci Rp 5.000).
 */
@Composable
fun LayarJualSatuan(
    barang: BarangLatihan,
    modeAwal: ModeJualSatuan = ModeJualSatuan.NOMINAL,
    onKembali: () -> Unit,
    pesanGagal: String? = null,
    pesanSukses: String? = null,
    sedangProses: Boolean = false,
    onTambahKeKeranjang: ((SatuanLatihan, ModeJualSatuan, Long?, Long?) -> Unit)? = null,
) {
    var indeksSatuan by remember { mutableIntStateOf(0) }
    val satuan = barang.satuanList.getOrElse(indeksSatuan) {
        SatuanLatihan(nama = "Kg", isiDasar = 1L, hargaJualRp = 18_000L, adalahDasar = true, bolehPecahan = true)
    }
    var mode by remember {
        mutableStateOf(if (satuan.bolehPecahan) modeAwal else ModeJualSatuan.UTUH)
    }
    var jumlahUtuh by remember { mutableStateOf("2") }
    var beratGram by remember { mutableStateOf("1500") }
    var nominalRp by remember { mutableStateOf("5000") }

    val (teksJumlah, totalTerkunciRp, catatan) = when (mode) {
        ModeJualSatuan.UTUH -> {
            val qty = jumlahUtuh.toLongOrNull() ?: 0L
            val total = qty * satuan.hargaJualRp
            Triple(
                "$qty ${satuan.nama} (= ${qty * satuan.isiDasar} satuan dasar)",
                total,
                "Dijual utuh tanpa pecahan.",
            )
        }
        ModeJualSatuan.BERAT -> {
            val gram = beratGram.toLongOrNull() ?: 0L
            val total = bagiBulatHalfAwayFromZero(gram * satuan.hargaJualRp, 1_000L)
            Triple(
                "${formatAngkaId(gram)} gram",
                total,
                "Subtotal dihitung dari berat dan dibulatkan setengah menjauh dari nol.",
            )
        }
        ModeJualSatuan.NOMINAL -> {
            val nom = nominalRp.toLongOrNull() ?: 0L
            val gram = bagiBulatHalfAwayFromZero(nom * 1_000L, satuan.hargaJualRp)
            Triple(
                "${formatAngkaId(gram)} gram",
                nom,
                if (gram <= 0L) {
                    "Nominal terlalu kecil (kurang dari 1 gram)."
                } else {
                    "Total dikunci Rp ${formatAngkaId(nom)} (tidak dihitung ulang dari berat)."
                },
            )
        }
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
                text = "Jual: ${barang.nama}",
                color = AtaColors.Ink,
                fontSize = 20.sp,
                fontWeight = FontWeight.Bold,
            )
            OutlinedButton(
                onClick = onKembali,
                shape = RoundedCornerShape(10.dp),
                border = BorderStroke(1.dp, AtaColors.BorderStrong),
            ) {
                Text("Kembali", color = AtaColors.Ink)
            }
        }

        Text(
            text = "Pilih satuan dan cara jual (Mode Latihan tanpa server).",
            color = AtaColors.Muted,
            fontSize = 12.sp,
        )

        // Pilihan satuan barang
        Card(
            colors = CardDefaults.cardColors(containerColor = AtaColors.White),
            border = BorderStroke(1.dp, AtaColors.Border),
            shape = RoundedCornerShape(12.dp),
        ) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("1. Pilih Satuan", fontWeight = FontWeight.SemiBold, color = AtaColors.Ink)
                barang.satuanList.forEachIndexed { idx, s ->
                    val dipilih = idx == indeksSatuan
                    OutlinedButton(
                        onClick = {
                            indeksSatuan = idx
                            if (!s.bolehPecahan) mode = ModeJualSatuan.UTUH
                        },
                        shape = RoundedCornerShape(10.dp),
                        border = BorderStroke(
                            width = if (dipilih) 2.dp else 1.dp,
                            color = if (dipilih) AtaColors.Accent else AtaColors.BorderStrong,
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(
                            text = "${s.nama} — Rp ${formatAngkaId(s.hargaJualRp)} (${if (s.bolehPecahan) "Timbangan" else "Utuh"})",
                            color = if (dipilih) AtaColors.Accent else AtaColors.Ink,
                        )
                    }
                }
            }
        }

        // Pilihan mode jual
        Card(
            colors = CardDefaults.cardColors(containerColor = AtaColors.White),
            border = BorderStroke(1.dp, AtaColors.Border),
            shape = RoundedCornerShape(12.dp),
        ) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text("2. Cara Jual", fontWeight = FontWeight.SemiBold, color = AtaColors.Ink)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    TombolMode(
                        label = "Utuh",
                        aktif = mode == ModeJualSatuan.UTUH,
                        diizinkan = true,
                        modifier = Modifier.weight(1f),
                        onClick = { mode = ModeJualSatuan.UTUH },
                    )
                    TombolMode(
                        label = "Berat",
                        aktif = mode == ModeJualSatuan.BERAT,
                        diizinkan = satuan.bolehPecahan,
                        modifier = Modifier.weight(1f),
                        onClick = { mode = ModeJualSatuan.BERAT },
                    )
                    TombolMode(
                        label = "Nominal",
                        aktif = mode == ModeJualSatuan.NOMINAL,
                        diizinkan = satuan.bolehPecahan,
                        modifier = Modifier.weight(1f),
                        onClick = { mode = ModeJualSatuan.NOMINAL },
                    )
                }

                if (!satuan.bolehPecahan) {
                    Text(
                        text = "Barang bijian/dus ini hanya bisa dijual utuh.",
                        color = AtaColors.Muted,
                        fontSize = 12.sp,
                    )
                }

                when (mode) {
                    ModeJualSatuan.UTUH -> OutlinedTextField(
                        value = jumlahUtuh,
                        onValueChange = { jumlahUtuh = it.filter(Char::isDigit) },
                        label = { Text("Jumlah (${satuan.nama})") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    ModeJualSatuan.BERAT -> OutlinedTextField(
                        value = beratGram,
                        onValueChange = { beratGram = it.filter(Char::isDigit) },
                        label = { Text("Berat (gram)") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    ModeJualSatuan.NOMINAL -> OutlinedTextField(
                        value = nominalRp,
                        onValueChange = { nominalRp = it.filter(Char::isDigit) },
                        label = { Text("Beli berapa rupiah? (Rp)") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }

        // Ringkasan hasil hitung
        Card(
            modifier = Modifier.fillMaxWidth(),
            colors = CardDefaults.cardColors(containerColor = AtaColors.SurfaceSubtle),
            border = BorderStroke(1.dp, AtaColors.BorderStrong),
            shape = RoundedCornerShape(12.dp),
        ) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text("Hasil Hitungan", color = AtaColors.Muted, fontSize = 12.sp)
                Text(
                    text = teksJumlah,
                    color = AtaColors.Ink,
                    fontSize = 22.sp,
                    fontWeight = FontWeight.Bold,
                )
                Text(
                    text = "Total: Rp ${formatAngkaId(totalTerkunciRp)}",
                    color = AtaColors.Accent,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.Bold,
                )
                Text(text = catatan, color = AtaColors.Muted, fontSize = 12.sp)
            }
        }

        if (pesanGagal != null) {
            Card(
                modifier = Modifier.fillMaxWidth(),
                colors = CardDefaults.cardColors(containerColor = AtaColors.White),
                border = BorderStroke(1.dp, AtaColors.ErrorText),
                shape = RoundedCornerShape(12.dp),
            ) {
                Column(
                    modifier = Modifier.padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        text = "Belum Bisa Diproses",
                        color = AtaColors.ErrorText,
                        fontWeight = FontWeight.Bold,
                        fontSize = 14.sp,
                    )
                    Text(
                        text = pesanGagal,
                        color = AtaColors.Ink,
                        fontSize = 13.sp,
                    )
                }
            }
        }

        if (pesanSukses != null) {
            Card(
                modifier = Modifier.fillMaxWidth(),
                colors = CardDefaults.cardColors(containerColor = AtaColors.White),
                border = BorderStroke(1.dp, AtaColors.Accent),
                shape = RoundedCornerShape(12.dp),
            ) {
                Text(
                    text = pesanSukses,
                    color = AtaColors.Accent,
                    fontWeight = FontWeight.Medium,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(14.dp),
                )
            }
        }

        if (onTambahKeKeranjang != null) {
            Button(
                enabled = !sedangProses,
                onClick = {
                    when (mode) {
                        ModeJualSatuan.UTUH -> {
                            val jml = (jumlahUtuh.toLongOrNull() ?: 1L).coerceAtLeast(1L)
                            onTambahKeKeranjang(satuan, mode, jml * 1_000L, null)
                        }
                        ModeJualSatuan.BERAT -> {
                            val gram = (beratGram.toLongOrNull() ?: 0L).coerceAtLeast(0L)
                            onTambahKeKeranjang(satuan, mode, gram, null)
                        }
                        ModeJualSatuan.NOMINAL -> {
                            val nom = (nominalRp.toLongOrNull() ?: 0L).coerceAtLeast(0L)
                            onTambahKeKeranjang(satuan, mode, null, nom)
                        }
                    }
                },
                shape = RoundedCornerShape(10.dp),
                colors = ButtonDefaults.buttonColors(containerColor = AtaColors.Accent),
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text(if (sedangProses) "Menambahkan..." else "Masukkan ke Keranjang")
            }
        }
    }
}

@Composable
private fun TombolMode(
    label: String,
    aktif: Boolean,
    diizinkan: Boolean,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    if (aktif) {
        Button(
            onClick = onClick,
            enabled = diizinkan,
            shape = RoundedCornerShape(10.dp),
            colors = ButtonDefaults.buttonColors(containerColor = AtaColors.Accent),
            modifier = modifier.height(44.dp),
        ) {
            Text(label, fontSize = 13.sp)
        }
    } else {
        OutlinedButton(
            onClick = onClick,
            enabled = diizinkan,
            shape = RoundedCornerShape(10.dp),
            border = BorderStroke(1.dp, AtaColors.BorderStrong),
            modifier = modifier.height(44.dp),
        ) {
            Text(label, color = if (diizinkan) AtaColors.Ink else AtaColors.Muted, fontSize = 13.sp)
        }
    }
}
