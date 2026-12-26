package id.ata.kasir

import android.content.Context
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog

/**
 * Pilihan preset tema warna aplikasi Ata Kasir (murni preferensi tampilan UI).
 */
enum class TemaAta(
    val kunci: String,
    val nama: String,
    val keterangan: String,
) {
    FOREST(
        kunci = "forest",
        nama = "Forest & Batu",
        keterangan = "Hijau hutan tua yang tenang di atas abu-kabut lembut.",
    ),
    MIDNIGHT(
        kunci = "midnight",
        nama = "Midnight Slate",
        keterangan = "Biru-tinta gelap di atas putih-salju dingin yang tegas.",
    ),
    ESPRESSO(
        kunci = "espresso",
        nama = "Espresso & Krim",
        keterangan = "Cokelat kopi tua di atas krem linen hangat dan ramah.",
    );

    companion object {
        fun dariKunci(kunci: String?): TemaAta =
            entries.firstOrNull { it.kunci == kunci } ?: FOREST
    }
}

/**
 * Token warna satu preset tema agar seluruh layar tampil serasi dan tidak kaku.
 */
data class PaletAta(
    val white: Color,
    val background: Color,
    val surfaceSubtle: Color,
    val surfaceInput: Color,
    val border: Color,
    val borderStrong: Color,
    val charcoal: Color,
    val ink: Color,
    val muted: Color,
    val subtleText: Color,
    val accent: Color,
    val accentSoft: Color,
    val accentBorder: Color,
    val accentText: Color,
    val disabledBg: Color,
    val disabledText: Color,
    val offlineDot: Color,
    val errorBg: Color,
    val errorBorder: Color,
    val errorText: Color,
    val successBg: Color,
    val successBorder: Color,
    val successText: Color,
)

private val PaletForest = PaletAta(
    white = Color(0xFFFFFFFF),
    background = Color(0xFFF3F4F2),
    surfaceSubtle = Color(0xFFEAECE8),
    surfaceInput = Color(0xFFF7F8F6),
    border = Color(0xFFDFE3DD),
    borderStrong = Color(0xFFC8CFC5),
    charcoal = Color(0xFF254B3C),
    ink = Color(0xFF1A211E),
    muted = Color(0xFF5F6B65),
    subtleText = Color(0xFF8C9791),
    accent = Color(0xFF254B3C),
    accentSoft = Color(0xFFE6EFEA),
    accentBorder = Color(0xFFC2D8CC),
    accentText = Color(0xFF1E3E31),
    disabledBg = Color(0xFFDFE3DD),
    disabledText = Color(0xFF8C9791),
    offlineDot = Color(0xFF6B7771),
    errorBg = Color(0xFFF9ECEB),
    errorBorder = Color(0xFFE6C2BE),
    errorText = Color(0xFF9E3B33),
    successBg = Color(0xFFE6EFEA),
    successBorder = Color(0xFFC2D8CC),
    successText = Color(0xFF1E3E31),
)

private val PaletMidnight = PaletAta(
    white = Color(0xFFFFFFFF),
    background = Color(0xFFF4F5F7),
    surfaceSubtle = Color(0xFFE9ECF1),
    surfaceInput = Color(0xFFF8F9FB),
    border = Color(0xFFDDE2E9),
    borderStrong = Color(0xFFC5CDD8),
    charcoal = Color(0xFF243447),
    ink = Color(0xFF141B24),
    muted = Color(0xFF5B6675),
    subtleText = Color(0xFF8A94A3),
    accent = Color(0xFF243447),
    accentSoft = Color(0xFFE8EDF3),
    accentBorder = Color(0xFFC5D0DD),
    accentText = Color(0xFF1E2C3C),
    disabledBg = Color(0xFFDDE2E9),
    disabledText = Color(0xFF8A94A3),
    offlineDot = Color(0xFF6B7685),
    errorBg = Color(0xFFF9ECEC),
    errorBorder = Color(0xFFE6C2C2),
    errorText = Color(0xFF9B3434),
    successBg = Color(0xFFE8EDF3),
    successBorder = Color(0xFFC5D0DD),
    successText = Color(0xFF1E2C3C),
)

private val PaletEspresso = PaletAta(
    white = Color(0xFFFFFEFC),
    background = Color(0xFFF6F3EE),
    surfaceSubtle = Color(0xFFEDE8E0),
    surfaceInput = Color(0xFFFAF7F3),
    border = Color(0xFFE1D9CD),
    borderStrong = Color(0xFFCEC3B3),
    charcoal = Color(0xFF5C4332),
    ink = Color(0xFF231C17),
    muted = Color(0xFF6E6259),
    subtleText = Color(0xFF9B8F85),
    accent = Color(0xFF5C4332),
    accentSoft = Color(0xFFF1EAE3),
    accentBorder = Color(0xFFD9C9B9),
    accentText = Color(0xFF4A3527),
    disabledBg = Color(0xFFE1D9CD),
    disabledText = Color(0xFF9B8F85),
    offlineDot = Color(0xFF7D7066),
    errorBg = Color(0xFFF8ECEA),
    errorBorder = Color(0xFFE5C4BF),
    errorText = Color(0xFF9A3D34),
    successBg = Color(0xFFF1EAE3),
    successBorder = Color(0xFFD9C9B9),
    successText = Color(0xFF4A3527),
)

fun paletUntuk(tema: TemaAta): PaletAta = when (tema) {
    TemaAta.FOREST -> PaletForest
    TemaAta.MIDNIGHT -> PaletMidnight
    TemaAta.ESPRESSO -> PaletEspresso
}

private val LocalAtaColors = staticCompositionLocalOf { PaletForest }

/**
 * Akses warna aktif yang otomatis mengikuti preset tema yang dipilih pengguna.
 */
object AtaColors {
    val White: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.white
    val Background: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.background
    val SurfaceSubtle: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.surfaceSubtle
    val SurfaceInput: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.surfaceInput
    val Border: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.border
    val BorderStrong: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.borderStrong
    val Charcoal: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.charcoal
    val Ink: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.ink
    val Muted: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.muted
    val SubtleText: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.subtleText
    val Accent: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.accent
    val AccentSoft: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.accentSoft
    val AccentBorder: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.accentBorder
    val AccentText: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.accentText
    val DisabledBg: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.disabledBg
    val DisabledText: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.disabledText
    val OfflineDot: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.offlineDot
    val ErrorBg: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.errorBg
    val ErrorBorder: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.errorBorder
    val ErrorText: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.errorText
    val SuccessBg: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.successBg
    val SuccessBorder: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.successBorder
    val SuccessText: Color @Composable @ReadOnlyComposable get() = LocalAtaColors.current.successText
}

/**
 * Penyimpan preferensi tema UI memakai SharedPreferences lokal (tanpa data toko/uang).
 */
object PenyimpanTema {
    private const val NAMA_PREFS = "ata_ui_prefs"
    private const val KUNCI_TEMA = "tema_preset"

    fun muat(context: Context): TemaAta {
        val prefs = context.getSharedPreferences(NAMA_PREFS, Context.MODE_PRIVATE)
        return TemaAta.dariKunci(prefs.getString(KUNCI_TEMA, TemaAta.FOREST.kunci))
    }

    fun simpan(context: Context, tema: TemaAta) {
        context.getSharedPreferences(NAMA_PREFS, Context.MODE_PRIVATE)
            .edit()
            .putString(KUNCI_TEMA, tema.kunci)
            .apply()
    }
}

@Composable
fun AtaTheme(
    tema: TemaAta = TemaAta.FOREST,
    content: @Composable () -> Unit,
) {
    val palet = paletUntuk(tema)
    val skema = lightColorScheme(
        primary = palet.accent,
        onPrimary = palet.white,
        primaryContainer = palet.accentSoft,
        onPrimaryContainer = palet.accentText,
        secondary = palet.ink,
        onSecondary = palet.white,
        secondaryContainer = palet.surfaceSubtle,
        onSecondaryContainer = palet.ink,
        background = palet.background,
        onBackground = palet.ink,
        surface = palet.white,
        onSurface = palet.ink,
        surfaceVariant = palet.surfaceSubtle,
        onSurfaceVariant = palet.muted,
        outline = palet.borderStrong,
        outlineVariant = palet.border,
        error = palet.errorText,
        onError = palet.white,
        errorContainer = palet.errorBg,
        onErrorContainer = palet.errorText,
    )

    CompositionLocalProvider(LocalAtaColors provides palet) {
        MaterialTheme(
            colorScheme = skema,
            content = content,
        )
    }
}

/**
 * Dialog ringkas untuk mengganti preset warna tema aplikasi secara langsung.
 */
@Composable
internal fun DialogPilihTema(
    temaAktif: TemaAta,
    onPilihTema: (TemaAta) -> Unit,
    onTutup: () -> Unit,
) {
    Dialog(onDismissRequest = onTutup) {
        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(20.dp),
            color = AtaColors.White,
            border = BorderStroke(1.dp, AtaColors.Border),
        ) {
            Column(
                modifier = Modifier.padding(18.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        text = "Pilih tema warna",
                        color = AtaColors.Ink,
                        fontSize = 18.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = (-0.3).sp,
                    )
                    Text(
                        text = "Pilihan tersimpan di perangkat ini dan langsung diterapkan.",
                        color = AtaColors.Muted,
                        fontSize = 12.sp,
                    )
                }

                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    TemaAta.entries.forEach { tema ->
                        val p = paletUntuk(tema)
                        val terpilih = tema == temaAktif
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(14.dp))
                                .background(if (terpilih) p.accentSoft else p.background)
                                .border(
                                    BorderStroke(
                                        width = if (terpilih) 1.5.dp else 1.dp,
                                        color = if (terpilih) p.accent else p.border,
                                    ),
                                    RoundedCornerShape(14.dp),
                                )
                                .clickable {
                                    onPilihTema(tema)
                                    onTutup()
                                }
                                .padding(horizontal = 12.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(34.dp)
                                    .clip(CircleShape)
                                    .background(p.accent)
                                    .border(BorderStroke(2.dp, p.white), CircleShape),
                                contentAlignment = Alignment.Center,
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(12.dp)
                                        .clip(CircleShape)
                                        .background(p.background),
                                )
                            }
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = tema.nama,
                                    color = p.ink,
                                    fontSize = 14.sp,
                                    fontWeight = FontWeight.SemiBold,
                                )
                                Text(
                                    text = tema.keterangan,
                                    color = p.muted,
                                    fontSize = 11.sp,
                                    lineHeight = 15.sp,
                                )
                            }
                            if (terpilih) {
                                Text(
                                    text = "Aktif",
                                    color = p.accentText,
                                    fontSize = 11.sp,
                                    fontWeight = FontWeight.SemiBold,
                                )
                            }
                        }
                    }
                }

                Spacer(modifier = Modifier.height(2.dp))
                OutlinedButton(
                    onClick = onTutup,
                    shape = RoundedCornerShape(12.dp),
                    border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(44.dp),
                ) {
                    Text(
                        text = "Tutup",
                        color = AtaColors.Ink,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
        }
    }
}
