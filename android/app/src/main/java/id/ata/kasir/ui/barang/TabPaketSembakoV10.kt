package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiItemPaketSembako

/**
 * Tab **Paket Sembako** di dalam modal Tambah Barang (`ata-pos-ultimate-v10.html`).
 * Daftar nama & satuan berasal dari Rust **tanpa harga** (bukan data contoh);
 * owner memilih barang dan mengisi harga jual sendiri.
 */
@Composable
fun TabPaketSembakoV10(
    daftarPaket: List<FfiItemPaketSembako>,
    pinSesiAktif: Boolean,
    pinMasukan: String,
    onSimpanTerpilih: (List<Pair<FfiItemPaketSembako, String>>) -> Unit,
) {
    val dipilih = remember { mutableStateMapOf<String, Boolean>() }
    val hargaPerKode = remember { mutableStateMapOf<String, String>() }

    Column(
        verticalArrangement = Arrangement.spacedBy(8.dp),
        modifier = Modifier
            .fillMaxWidth()
            .testTag("panel_paket_sembako"),
    ) {
        Text(
            text = "Daftar nama dan satuan tanpa harga. Centang barang dan isi harga jual toko Anda sendiri.",
            fontFamily = PlusJakartaSans,
            fontSize = 11.5.sp,
            color = AtaSlateMuted,
        )
        daftarPaket.forEach { item ->
            val checked = dipilih[item.kode] == true
            val harga = hargaPerKode[item.kode].orEmpty()
            Surface(
                shape = RoundedCornerShape(12.dp),
                color = Color.White,
                border = BorderStroke(1.dp, AtaBorder),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                    modifier = Modifier.padding(10.dp),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Checkbox(
                            checked = checked,
                            onCheckedChange = { dipilih[item.kode] = it },
                            modifier = Modifier.testTag("cek_paket_${item.kode}"),
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "${item.avatarSimbol} ${item.nama}",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 13.sp,
                                color = AtaInk,
                            )
                            Text(
                                text = "${item.satuanDasar} · ${item.kategori}",
                                fontFamily = PlusJakartaSans,
                                fontSize = 11.sp,
                                color = AtaSlateMuted,
                            )
                        }
                    }
                    if (checked) {
                        OutlinedTextField(
                            value = harga,
                            onValueChange = { hargaPerKode[item.kode] = it },
                            label = { Text("Harga jual Anda (Rp)") },
                            singleLine = true,
                            modifier = Modifier
                                .fillMaxWidth()
                                .testTag("input_harga_paket_${item.kode}"),
                        )
                    }
                }
            }
        }
        Button(
            onClick = {
                val terpilih = daftarPaket
                    .filter { dipilih[it.kode] == true }
                    .map { it to hargaPerKode[it.kode].orEmpty() }
                if (terpilih.isNotEmpty() && (pinSesiAktif || pinMasukan.isNotEmpty())) {
                    onSimpanTerpilih(terpilih)
                }
            },
            modifier = Modifier
                .fillMaxWidth()
                .testTag("btn_tambahkan_paket_terpilih"),
        ) {
            Text("Tambahkan Terpilih")
        }
    }
}
