package id.ata.kasir.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import id.ata.kasir.R

val AtaSlateDark = Color(0xFF1E293B)
val AtaInk = Color(0xFF0F172A)
val AtaSlateMuted = Color(0xFF64748B)
val AtaSlateHint = Color(0xFF94A3B8)
val AtaBorder = Color(0xFFE2E8F0)
val AtaBorderStrong = Color(0xFFCBD5E1)
val AtaSurfaceSoft = Color(0xFFF8FAFC)
val AtaEmerald = Color(0xFF059669)
val AtaRed = Color(0xFFDC2626)
val AtaAmberBg = Color(0xFFFEF3C7)
val AtaAmberBorder = Color(0xFFFDE68A)
val AtaAmberText = Color(0xFFB45309)
val AtaAmberDot = Color(0xFFF59E0B)

val PlusJakartaSans = FontFamily(
    Font(R.font.plus_jakarta_sans_regular, FontWeight.Normal),
    Font(R.font.plus_jakarta_sans_medium, FontWeight.Medium),
    Font(R.font.plus_jakarta_sans_semibold, FontWeight.SemiBold),
    Font(R.font.plus_jakarta_sans_bold, FontWeight.Bold),
    Font(R.font.plus_jakarta_sans_extrabold, FontWeight.ExtraBold),
)

private val AtaColorScheme = lightColorScheme(
    primary = AtaSlateDark,
    onPrimary = Color.White,
    background = Color.White,
    onBackground = AtaInk,
    surface = Color.White,
    onSurface = AtaInk,
    error = AtaRed,
    onError = Color.White,
    outline = AtaBorder,
)

private val AtaTypography = Typography(
    headlineSmall = TextStyle(
        fontFamily = PlusJakartaSans,
        fontWeight = FontWeight.Bold,
        fontSize = 24.sp,
        letterSpacing = (-0.6).sp,
        color = AtaSlateDark,
    ),
    titleLarge = TextStyle(
        fontFamily = PlusJakartaSans,
        fontWeight = FontWeight.Bold,
        fontSize = 20.sp,
        color = AtaInk,
    ),
    bodyMedium = TextStyle(
        fontFamily = PlusJakartaSans,
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        color = AtaInk,
    ),
    labelLarge = TextStyle(
        fontFamily = PlusJakartaSans,
        fontWeight = FontWeight.SemiBold,
        fontSize = 14.sp,
    ),
    labelSmall = TextStyle(
        fontFamily = PlusJakartaSans,
        fontWeight = FontWeight.Medium,
        fontSize = 12.sp,
        color = AtaSlateMuted,
    ),
)

@Composable
fun AtaTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = AtaColorScheme,
        typography = AtaTypography,
        content = content,
    )
}
