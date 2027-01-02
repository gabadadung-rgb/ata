package id.ata.kasir.ui.komponen

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.R
import id.ata.kasir.ui.theme.AtaAmberBg
import id.ata.kasir.ui.theme.AtaAmberBorder
import id.ata.kasir.ui.theme.AtaAmberDot
import id.ata.kasir.ui.theme.AtaAmberText
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSlateHint
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.PlusJakartaSans

@Composable
fun LatarIlustrasiUmkm(modifier: Modifier = Modifier) {
    Box(modifier = modifier.fillMaxWidth()) {
        Image(
            painter = painterResource(id = R.drawable.ilustrasi_umkm),
            contentDescription = null,
            contentScale = ContentScale.FillWidth,
            modifier = Modifier
                .fillMaxWidth()
                .alpha(0.22f),
        )
        Box(
            modifier = Modifier
                .matchParentSize()
                .background(
                    Brush.verticalGradient(
                        0f to Color.White,
                        0.45f to Color.White.copy(alpha = 0.45f),
                        1f to Color.Transparent,
                    ),
                ),
        )
    }
}

@Composable
fun LogoAta(
    ukuranIkon: Dp,
    ukuranTeks: TextUnit,
    modifier: Modifier = Modifier,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
        modifier = modifier,
    ) {
        Image(
            painter = painterResource(id = R.drawable.ata_logo),
            contentDescription = "Logo ata",
            modifier = Modifier.size(ukuranIkon),
        )
        Spacer(modifier = Modifier.width(8.dp))
        Text(
            text = "ata",
            fontFamily = PlusJakartaSans,
            fontWeight = FontWeight.Bold,
            fontSize = ukuranTeks,
            letterSpacing = (-1.2).sp,
            color = AtaSlateDark,
        )
    }
}

/**
 * Titik status koneksi nyata dari Rust (`ViewState.sync.connected`).
 * Tidak dapat diubah manual oleh pengguna.
 */
@Composable
fun TitikStatusKoneksi(
    terhubung: Boolean,
    modifier: Modifier = Modifier,
) {
    val warnaTitik = if (terhubung) AtaEmerald else AtaRed
    val label = if (terhubung) "Online" else "Offline"
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .size(22.dp)
            .clip(CircleShape)
            .background(warnaTitik.copy(alpha = 0.16f))
            .semantics { contentDescription = "Status koneksi $label" },
    ) {
        Box(
            modifier = Modifier
                .size(10.dp)
                .clip(CircleShape)
                .background(warnaTitik),
        )
    }
}

@Composable
fun FooterTerenkripsi(
    dataTerenkripsi: Boolean,
    modifier: Modifier = Modifier,
) {
    if (!dataTerenkripsi) return
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .fillMaxWidth()
            .padding(top = 8.dp),
    ) {
        Surface(
            shape = RoundedCornerShape(999.dp),
            color = Color.White.copy(alpha = 0.94f),
            border = BorderStroke(1.dp, AtaBorder.copy(alpha = 0.7f)),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.Center,
                modifier = Modifier.padding(horizontal = 12.dp, vertical = 5.dp),
            ) {
                Image(
                    painter = painterResource(id = R.drawable.ic_ata_lock),
                    contentDescription = null,
                    modifier = Modifier.size(13.dp),
                )
                Spacer(modifier = Modifier.width(6.dp))
                Text(
                    text = "Data Terenkripsi",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Medium,
                    fontSize = 11.5.sp,
                    color = AtaSlateMuted,
                )
            }
        }
    }
}
