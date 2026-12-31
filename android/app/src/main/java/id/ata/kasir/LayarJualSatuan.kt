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
import androidx.compose.runtime.LaunchedEffect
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

internal fun ModeJualSatuan.keFfi(): uniffi.ata_ffi.FfiModeJualSatuan = when (this) {
    ModeJualSatuan.UTUH -> uniffi.ata_ffi.FfiModeJualSatuan.UTUH
    ModeJualSatuan.BERAT -> uniffi.ata_ffi.FfiModeJualSatuan.BERAT
    ModeJualSatuan.NOMINAL -> uniffi.ata_ffi.FfiModeJualSatuan.NOMINAL
}

internal fun uniffi.ata_ffi.FfiModeJualSatuan.keUi(): ModeJualSatuan = when (this) {
    uniffi.ata_ffi.FfiModeJualSatuan.UTUH -> ModeJualSatuan.UTUH
    uniffi.ata_ffi.FfiModeJualSatuan.BERAT -> ModeJualSatuan.BERAT
    uniffi.ata_ffi.FfiModeJualSatuan.NOMINAL -> ModeJualSatuan.NOMINAL
}

/**
 * Layar Jual per Biji / Berat / Nominal (PR-2.1, bahasa awam).
 *
 * Seluruh hitungan, pembulatan, dan skala `milli` dilakukan di `ata-core` lewat UniFFI.
 */
@Composable
fun LayarJualSatuan(
    barang: BarangLatihan,
    modeAwal: ModeJualSatuan = ModeJualSatuan.NOMINAL,
    onKembali: () -> Unit,
    pesanGagal: String? = null,
    pesanSukses: String? = null,
    sedangProses: Boolean = false,
    onHitungPratinjau: (suspend (Int, ModeJualSatuan, String) -> uniffi.ata_ffi.FfiPratinjauJualSatuan?)? = null,
    onTambahKeKeranjang: ((SatuanLatihan, ModeJualSatuan, Long?, Long?) -> Unit)? = null,
) {
    var indeksSatuan by remember { mutableIntStateOf(0) }
    val satuan = barang.satuanList.getOrElse(indeksSatuan) {
        val bawaan = uniffi.ata_ffi.satuanBawaanFfi()
        SatuanLatihan(
            nama = bawaan.nama,
            isiDasar = bawaan.isiDasar,
            hargaJualRp = bawaan.hargaJualRp,
            adalahDasar = bawaan.adalahDasar,
            bolehPecahan = bawaan.bolehPecahan,
        )
    }
    var mode by remember {
        mutableStateOf(uniffi.ata_ffi.modeJualYangDiizinkanFfi(modeAwal.keFfi(), satuan.bolehPecahan).keUi())
    }
    var jumlahUtuh by remember { mutableStateOf("2") }
    var beratGram by remember { mutableStateOf("1500") }
    var nominalRp by remember { mutableStateOf("5000") }

    val teksInputAktif = when (mode) {
        ModeJualSatuan.UTUH -> jumlahUtuh
        ModeJualSatuan.BERAT -> beratGram
        ModeJualSatuan.NOMINAL -> nominalRp
    }
    val penjagaPratinjau = remember { PenjagaVersiPratinjau() }
    var pratinjau by remember { mutableStateOf<uniffi.ata_ffi.FfiPratinjauJualSatuan?>(null) }
    var sedangHitungPratinjau by remember { mutableStateOf(false) }

    LaunchedEffect(barang.nama, indeksSatuan, mode, teksInputAktif, onHitungPratinjau) {
        val hitung = onHitungPratinjau
        val kunciIsian = "${barang.nama}|$indeksSatuan|${mode.name}|$teksInputAktif"
        val versi = penjagaPratinjau.mulai(kunciIsian)
        pratinjau = null
        if (hitung == null) {
            sedangHitungPratinjau = false
            return@LaunchedEffect
        }
        sedangHitungPratinjau = true
        val hasil = hitung(indeksSatuan, mode, teksInputAktif)
        if (penjagaPratinjau.apakahHasilMasihBerlaku(versi, kunciIsian)) {
            pratinjau = hasil
            sedangHitungPratinjau = false
        }
    }

    val teksJumlah = if (sedangHitungPratinjau) "Menghitung..." else (pratinjau?.teksJumlah ?: "-")
    val totalTerkunciRp = pratinjau?.totalRp ?: 0L
    val catatan = if (sedangHitungPratinjau) {
        "Sedang menghitung dari database HP..."
    } else {
        pratinjau?.catatan ?: "Menunggu perhitungan dari database HP..."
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
                            mode = uniffi.ata_ffi.modeJualYangDiizinkanFfi(mode.keFfi(), s.bolehPecahan).keUi()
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
            val hasilAktif = pratinjau
            Button(
                enabled = !sedangProses && !sedangHitungPratinjau && hasilAktif != null && hasilAktif.pesanGagal == null,
                onClick = {
                    if (!sedangHitungPratinjau && hasilAktif != null && hasilAktif.pesanGagal == null) {
                        onTambahKeKeranjang(satuan, mode, hasilAktif.qtyMilli, hasilAktif.nominalTerkunciRp)
                    }
                },
                shape = RoundedCornerShape(10.dp),
                colors = ButtonDefaults.buttonColors(containerColor = AtaColors.Accent),
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text(
                    when {
                        sedangProses -> "Menambahkan..."
                        sedangHitungPratinjau -> "Menghitung..."
                        else -> "Masukkan ke Keranjang"
                    },
                )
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
