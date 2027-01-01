package id.ata.kasir.ui.komponen

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSlateHint
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiScreen

/**
 * Bilah navigasi bawah mengikuti gaya acuan HTML.
 *
 * Tab `Barang` hanya ditampilkan bila `bolehKelolaBarang == true` (keputusan dari Rust).
 * Menyembunyikan tab bukan pengamanan: `ata-core` tetap menolak aksi non-Owner.
 */
@Composable
fun NavigasiBawahAta(
    layarAktif: FfiScreen,
    bolehKelolaBarang: Boolean,
    onPilihLayar: (FfiScreen) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier = modifier.fillMaxWidth().background(Color.White)) {
        HorizontalDivider(thickness = 1.dp, color = AtaBorder)
        Row(
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .height(60.dp)
                .padding(horizontal = 12.dp, vertical = 6.dp),
        ) {
            ItemNavigasi(
                label = "Kasir",
                aktif = layarAktif == FfiScreen.JUAL,
                tag = "nav_tab_kasir",
                onClick = { onPilihLayar(FfiScreen.JUAL) },
                modifier = Modifier.weight(1f),
            )
            if (bolehKelolaBarang) {
                ItemNavigasi(
                    label = "Barang",
                    aktif = layarAktif == FfiScreen.BARANG,
                    tag = "nav_tab_barang",
                    onClick = { onPilihLayar(FfiScreen.BARANG) },
                    modifier = Modifier.weight(1f),
                )
            }
            ItemNavigasi(
                label = "Tutup Kasir",
                aktif = layarAktif == FfiScreen.TUTUP_KASIR,
                tag = "nav_tab_tutup",
                onClick = { onPilihLayar(FfiScreen.TUTUP_KASIR) },
                modifier = Modifier.weight(1f),
            )
        }
    }
}

@Composable
private fun ItemNavigasi(
    label: String,
    aktif: Boolean,
    tag: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val bg = if (aktif) Color(0xFFF1F5F9) else Color.Transparent
    val warnaTeks = if (aktif) AtaSlateDark else AtaSlateHint
    val tebal = if (aktif) FontWeight.SemiBold else FontWeight.Medium

    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
        modifier = modifier
            .height(48.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(bg)
            .clickable(onClick = onClick)
            .testTag(tag),
    ) {
        Text(
            text = label,
            fontFamily = PlusJakartaSans,
            fontWeight = tebal,
            fontSize = 12.sp,
            color = warnaTeks,
        )
    }
}
