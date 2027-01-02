package id.ata.kasir.ui.komponen

import android.app.Activity
import android.view.WindowManager
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaRed
import id.ata.kasir.ui.theme.PlusJakartaSans

/**
 * Dialog tampil sekali untuk Kode Pemulihan (`ADR-0053`).
 * Memasang `FLAG_SECURE` selama dialog terbuka agar tidak dapat di-screenshot.
 */
@Composable
fun DialogKodePemulihan(
    kodePemulihan: String,
    onSudahDisimpan: () -> Unit,
) {
    val context = LocalContext.current
    DisposableEffect(Unit) {
        val window = (context as? Activity)?.window
        window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        onDispose {
            window?.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
    }

    Dialog(onDismissRequest = {}) {
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = Color.White,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(12.dp),
                modifier = Modifier.padding(20.dp),
            ) {
                Text(
                    text = "Kode Pemulihan (Tampil Sekali)",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 16.sp,
                    color = AtaInk,
                )
                Text(
                    text = kodePemulihan,
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.ExtraBold,
                    fontSize = 15.sp,
                    color = AtaInk,
                )
                Text(
                    text = "Simpan kode ini di tempat aman. Layar ini tidak dapat di-screenshot. Bila PIN dan Kode Pemulihan sama-sama hilang, data tidak dapat dipulihkan.",
                    fontFamily = PlusJakartaSans,
                    fontSize = 12.sp,
                    color = AtaRed,
                )
                Button(
                    onClick = onSudahDisimpan,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(text = "Saya Sudah Mencatat")
                }
            }
        }
    }
}
