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
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.ata_ffi.FfiBarangDenganSatuanView

/**
 * Layar Daftar Barang Tersimpan dari database SQLite lokal (PR-4e, bahasa awam).
 *
 * Menampilkan nama barang, kode, rak, daftar satuan beserta harga, dan tombol
 * "Jual Barang" untuk langsung membuka layar jual Utuh / Berat / Nominal.
 */
@Composable
fun LayarDaftarBarang(
    daftar: List<FfiBarangDenganSatuanView>,
    sedangMemuat: Boolean,
    pesanStatus: String? = null,
    onTambahBarang: () -> Unit,
    onJualBarang: (FfiBarangDenganSatuanView) -> Unit,
    onKembali: () -> Unit,
) {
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
                text = "Daftar Barang Tersimpan",
                color = AtaColors.Ink,
                fontSize = 20.sp,
                fontWeight = FontWeight.Bold,
            )
            OutlinedButton(onClick = onKembali, shape = RoundedCornerShape(10.dp)) {
                Text("Tutup", color = AtaColors.Ink)
            }
        }

        Text(
            text = "Data diambil langsung dari database HP (Mode Latihan tidak terkirim ke server).",
            color = AtaColors.Muted,
            fontSize = 13.sp,
        )

        Button(
            onClick = onTambahBarang,
            shape = RoundedCornerShape(10.dp),
            colors = ButtonDefaults.buttonColors(containerColor = AtaColors.Accent),
            modifier = Modifier.fillMaxWidth().height(46.dp),
        ) {
            Text("+ Tambah Barang Baru")
        }

        if (pesanStatus != null) {
            Card(
                modifier = Modifier.fillMaxWidth(),
                colors = CardDefaults.cardColors(containerColor = AtaColors.SurfaceSubtle),
                border = BorderStroke(1.dp, AtaColors.Accent),
                shape = RoundedCornerShape(10.dp),
            ) {
                Text(
                    text = pesanStatus,
                    color = AtaColors.Accent,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.padding(12.dp),
                )
            }
        }

        if (sedangMemuat) {
            Text("Membaca barang dari database HP...", color = AtaColors.Muted, fontSize = 14.sp)
        } else if (daftar.isEmpty()) {
            Card(
                modifier = Modifier.fillMaxWidth(),
                colors = CardDefaults.cardColors(containerColor = AtaColors.White),
                border = BorderStroke(1.dp, AtaColors.Border),
                shape = RoundedCornerShape(12.dp),
            ) {
                Text(
                    text = "Belum ada barang dengan satuan tersimpan. Ketuk \"+ Tambah Barang Baru\" untuk mulai.",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(16.dp),
                )
            }
        } else {
            // Tampilkan barang yang memiliki satuan terlebih dahulu agar mudah langsung dijual.
            val terurut = daftar.sortedByDescending { it.units.isNotEmpty() }
            for (item in terurut) {
                KartuBarangTersimpan(item = item, onJual = { onJualBarang(item) })
            }
        }
    }
}

@Composable
private fun KartuBarangTersimpan(
    item: FfiBarangDenganSatuanView,
    onJual: () -> Unit,
) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = AtaColors.White),
        border = BorderStroke(1.dp, AtaColors.Border),
        shape = RoundedCornerShape(12.dp),
    ) {
        Column(
            modifier = Modifier.padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    text = item.name,
                    color = AtaColors.Ink,
                    fontSize = 16.sp,
                    fontWeight = FontWeight.Bold,
                )
                val infoRak = buildList {
                    add("Kode: ${item.sku}")
                    if (item.primaryLocation.isNotBlank()) add("Rak: ${item.primaryLocation}")
                    if (item.ownershipKind == "titipan") add("Titipan")
                }.joinToString(" · ")
                Text(text = infoRak, color = AtaColors.Muted, fontSize = 12.sp)
            }

            if (item.units.isEmpty()) {
                Text(
                    text = "Barang lama (belum ada satuan khusus).",
                    color = AtaColors.Muted,
                    fontSize = 12.sp,
                )
            } else {
                for (u in item.units) {
                    val isiTeks = uniffi.ata_ffi.formatQtyMilliFfi(u.conversionMilli)
                    val hargaTeks = u.sellPriceRp?.let { "Rp ${formatAngkaId(it)}" } ?: "Ikut harga dasar"
                    val jenisTeks = if (u.allowFraction) "Timbangan / nominal" else "Utuh"
                    val labelDasar = if (u.isBase) " (Dasar)" else " (isi $isiTeks)"
                    Text(
                        text = "• ${u.unitName}$labelDasar — $hargaTeks · $jenisTeks",
                        color = AtaColors.Ink,
                        fontSize = 13.sp,
                    )
                }
                OutlinedButton(
                    onClick = onJual,
                    shape = RoundedCornerShape(10.dp),
                    border = BorderStroke(1.dp, AtaColors.Accent),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("Jual Barang Ini", color = AtaColors.Accent, fontWeight = FontWeight.SemiBold)
                }
            }
        }
    }
}

/** Mengubah data barang dari database lokal ke model layar `LayarJualSatuan`. */
internal fun FfiBarangDenganSatuanView.keBarangLatihan(): BarangLatihan = BarangLatihan(
    nama = name,
    kode = sku,
    rakUtama = primaryLocation,
    rakCadangan = backupLocation,
    barangTitipan = ownershipKind == "titipan",
    pantauKedaluwarsa = trackExpiry,
    pengingatHari = expiryAlertDays,
    satuanList = units.map { u ->
        SatuanLatihan(
            nama = u.unitName,
            isiDasar = uniffi.ata_ffi.formatQtyMilliFfi(u.conversionMilli).substringBefore(',').toLongOrNull()?.coerceAtLeast(1L) ?: 1L,
            hargaJualRp = u.sellPriceRp ?: 0L,
            adalahDasar = u.isBase,
            bolehPecahan = u.allowFraction,
            barcode = u.barcode.orEmpty(),
        )
    },
)
