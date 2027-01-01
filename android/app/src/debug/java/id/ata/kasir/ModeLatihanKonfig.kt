package id.ata.kasir

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ui.theme.AtaAmberBg
import id.ata.kasir.ui.theme.AtaAmberBorder
import id.ata.kasir.ui.theme.AtaAmberDot
import id.ata.kasir.ui.theme.AtaAmberText
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiMesinKasir

/**
 * Konfigurasi dan komponen Mode Latihan khusus build DEBUG.
 * Pada build rilis berkas ini tidak ikut dikompilasi.
 */
object ModeLatihanKonfig {
    const val TERSEDIA: Boolean = true

    fun isiDataContohBilaPerlu(mesin: FfiMesinKasir, modeLatihan: Boolean) {
        if (!modeLatihan) return
        val state = mesin.stateSaatIni()
        if (state.users.isEmpty()) {
            mesin.isiDataContohDev()
        }
    }

    @Composable
    fun Tombol(
        aktif: Boolean,
        onToggle: () -> Unit,
        modifier: Modifier = Modifier,
    ) {
        Surface(
            shape = RoundedCornerShape(999.dp),
            color = Color.White.copy(alpha = 0.85f),
            border = BorderStroke(1.dp, if (aktif) AtaAmberBorder else AtaBorder),
            modifier = modifier
                .clip(RoundedCornerShape(999.dp))
                .clickable(onClick = onToggle),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp),
            ) {
                if (aktif) {
                    Box(
                        modifier = Modifier
                            .size(6.dp)
                            .clip(CircleShape)
                            .background(AtaAmberDot),
                    )
                    Spacer(modifier = Modifier.width(6.dp))
                }
                Text(
                    text = "Mode Latihan",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Medium,
                    fontSize = 12.sp,
                    color = if (aktif) AtaAmberText else AtaSlateMuted,
                )
            }
        }
    }

    @Composable
    fun Banner(
        onKeluar: () -> Unit,
        modifier: Modifier = Modifier,
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
            modifier = modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(AtaAmberBg)
                .border(1.dp, AtaAmberBorder, RoundedCornerShape(12.dp))
                .padding(horizontal = 14.dp, vertical = 10.dp),
        ) {
            Text(
                text = "Sandbox aktif · Data asli aman",
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.Medium,
                fontSize = 12.5.sp,
                color = AtaAmberText,
            )
            Text(
                text = "Keluar",
                fontFamily = PlusJakartaSans,
                fontWeight = FontWeight.SemiBold,
                fontSize = 12.5.sp,
                color = AtaAmberText,
                modifier = Modifier.clickable(onClick = onKeluar),
            )
        }
    }
}
