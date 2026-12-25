package id.ata.kasir

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

/**
 * Palet warna monokrom putih bersih dengan aksen abu-abu matte (ngedof).
 */
object AtaColors {
    val White = Color(0xFFFFFFFF)
    val Background = Color(0xFFFFFFFF)
    val SurfaceSubtle = Color(0xFFF4F5F7)
    val SurfaceInput = Color(0xFFF9FAFB)
    val Border = Color(0xFFE5E7EB)
    val BorderStrong = Color(0xFFD1D5DB)

    val Charcoal = Color(0xFF18181B)
    val Ink = Color(0xFF09090B)
    val Muted = Color(0xFF6B7280)
    val SubtleText = Color(0xFF9CA3AF)

    val DisabledBg = Color(0xFFE4E4E7)
    val DisabledText = Color(0xFF9CA3AF)

    val OfflineDot = Color(0xFF71717A)
    val ErrorBg = Color(0xFFFEF2F2)
    val ErrorBorder = Color(0xFFFECACA)
    val ErrorText = Color(0xFFB91C1C)

    val SuccessBg = Color(0xFFF0FDF4)
    val SuccessBorder = Color(0xFFBBF7D0)
    val SuccessText = Color(0xFF15803D)
}

private val AtaLightColorScheme = lightColorScheme(
    primary = AtaColors.Charcoal,
    onPrimary = AtaColors.White,
    primaryContainer = AtaColors.SurfaceSubtle,
    onPrimaryContainer = AtaColors.Ink,
    secondary = Color(0xFF3F3F46),
    onSecondary = AtaColors.White,
    secondaryContainer = AtaColors.SurfaceSubtle,
    onSecondaryContainer = AtaColors.Ink,
    background = AtaColors.Background,
    onBackground = AtaColors.Ink,
    surface = AtaColors.White,
    onSurface = AtaColors.Ink,
    surfaceVariant = AtaColors.SurfaceSubtle,
    onSurfaceVariant = AtaColors.Muted,
    outline = AtaColors.BorderStrong,
    outlineVariant = AtaColors.Border,
    error = AtaColors.ErrorText,
    onError = AtaColors.White,
    errorContainer = AtaColors.ErrorBg,
    onErrorContainer = AtaColors.ErrorText,
)

@Composable
fun AtaTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = AtaLightColorScheme,
        content = content,
    )
}
