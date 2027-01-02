package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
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
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans

/**
 * Kontrol **Expired Awal (opsional · MM/YYYY)** sesuai acuan `ata-pos-ultimate-v10.html`.
 * Perhitungan `+3 Bln`, `+6 Bln`, dan `+1 Thn` dilakukan 100% di `ata-core`.
 */
@Composable
fun BagianExpiredAwalV10(
    nilaiExpired: String,
    onNilaiBerubah: (String) -> Unit,
    onTambahBulan: (Int) -> Unit,
) {
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(
                text = "Expired Awal (opsional · MM/YYYY)",
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.SemiBold,
                fontSize = 12.sp,
                color = AtaSlateMuted,
            )
            Text(
                text = "Boleh kosong",
                fontFamily = PlusJakartaSans,
                fontSize = 10.sp,
                color = AtaSlateMuted,
            )
        }
        Spacer(modifier = Modifier.height(6.dp))
        Row(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            ChipExp("+3 Bln", "btn_exp_3_bln") { onTambahBulan(3) }
            ChipExp("+6 Bln", "btn_exp_6_bln") { onTambahBulan(6) }
            ChipExp("+1 Thn", "btn_exp_1_thn") { onTambahBulan(12) }
            ChipExp("Kosongkan", "btn_exp_kosongkan") { onNilaiBerubah("") }
        }
        Spacer(modifier = Modifier.height(6.dp))
        KotakInputSederhana(
            nilai = nilaiExpired,
            placeholder = "MM/YYYY (contoh: 12/2027)",
            onNilaiBerubah = onNilaiBerubah,
            modifier = Modifier.testTag("input_expired_awal"),
        )
    }
}

@Composable
private fun ChipExp(label: String, tag: String, onClick: () -> Unit) {
    Surface(
        shape = RoundedCornerShape(8.dp),
        color = Color(0xFFF1F5F9),
        border = BorderStroke(1.dp, AtaBorder),
        modifier = Modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable(onClick = onClick)
            .testTag(tag),
    ) {
        Text(
            text = label,
            fontFamily = PlusJakartaSans,
            fontWeight = FontWeight.SemiBold,
            fontSize = 10.5.sp,
            color = AtaSlateDark,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 5.dp),
        )
    }
}
