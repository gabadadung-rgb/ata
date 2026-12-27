package id.ata.kasir

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import uniffi.ata_ffi.FfiViewState

/**
 * Layar Status sinkron (tugas 4.2, ADR-0022).
 *
 * Layar ini hanya menampilkan nilai dari `ata-core` tanpa menghitung apa pun.
 * Selama pengirim HTTPS Android belum terpasang (tugas 4.2b), layar jujur
 * menampilkan "Belum terhubung ke server" dan TIDAK menyediakan tombol kirim.
 */
@Composable
internal fun LayarStatusSinkron(
    state: FfiViewState,
    sibuk: Boolean,
    versiCore: String,
    onKembali: () -> Unit,
    onBukaPilihTema: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val sync = state.sync
    val teksKoneksi = when {
        !sync.connected -> "Belum terhubung ke server"
        sync.heldStatus != null -> "Pengiriman ditahan"
        sync.online -> "Terhubung"
        else -> "Sedang offline"
    }
    val teksWaktuTerakhir = sync.lastSyncAtMs?.let { ms ->
        val fmt = SimpleDateFormat("dd/MM/yyyy HH:mm:ss", Locale.forLanguageTag("id-ID"))
        fmt.format(Date(ms))
    } ?: "Belum pernah"
    val teksUrutanTerkirim = if (sync.sentSeq == 0uL) "Belum ada" else "Urutan #${sync.sentSeq}"
    val teksUrutanCadangan = if (sync.durableSeq == 0uL) "Belum ada" else "Urutan #${sync.durableSeq}"

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(AtaColors.Background)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    text = "Status sinkron",
                    color = AtaColors.Ink,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    text = "${state.storeCode} · ${state.deviceCode}",
                    color = AtaColors.Muted,
                    fontSize = 12.sp,
                )
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                TombolTemaKecil(onClick = onBukaPilihTema)
                OutlinedButton(
                    onClick = onKembali,
                    enabled = !sibuk,
                    shape = RoundedCornerShape(10.dp),
                    border = BorderStroke(1.dp, AtaColors.Border),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                    modifier = Modifier.height(34.dp),
                ) {
                    Text(
                        text = "Kembali",
                        color = AtaColors.Ink,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
        }

        // Kartu status koneksi utama (jujur dan natural).
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(AtaColors.White)
                .border(1.dp, AtaColors.Border, RoundedCornerShape(12.dp))
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            PillStatus(
                teks = teksKoneksi,
                warnaBg = AtaColors.SurfaceSubtle,
                warnaBorder = if (sync.heldStatus != null) AtaColors.BorderStrong else AtaColors.Border,
                warnaTeks = AtaColors.Ink,
                warnaTitik = if (sync.online) AtaColors.Accent else AtaColors.OfflineDot,
            )
            if (!sync.connected) {
                Text(
                    text = "HP ini belum terhubung ke server. Semua transaksi tetap tersimpan aman di perangkat dan belum dikirim keluar.",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                    lineHeight = 18.sp,
                )
            }
            if (sync.heldStatus != null) {
                val pesanTahan = when (sync.heldStatus) {
                    "DEVICE_REJECTED" -> "Perangkat perlu didaftarkan ulang. Data di HP tetap aman dan tidak hilang."
                    "UNSUPPORTED_VERSION" -> "Server perlu diperbarui dulu sebelum catatan baru bisa dikirim."
                    else -> "Ada catatan yang perlu diperiksa dulu sebelum pengiriman dilanjutkan. Anda tetap bisa berjualan seperti biasa."
                }
                Text(
                    text = pesanTahan,
                    color = AtaColors.Ink,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                    lineHeight = 18.sp,
                )
            }
            if (sync.lastErrorCode != null && sync.heldStatus == null) {
                Text(
                    text = "Koneksi ke server sempat terganggu. Aplikasi akan mencoba mengirim ulang secara otomatis saat jaringan kembali stabil.",
                    color = AtaColors.Muted,
                    fontSize = 12.sp,
                    lineHeight = 17.sp,
                )
            }
        }

        // Rincian antrean dengan bahasa yang ramah pengguna.
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(AtaColors.White)
                .border(1.dp, AtaColors.Border, RoundedCornerShape(12.dp))
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = "Ringkasan antrean",
                color = AtaColors.Ink,
                fontSize = 14.sp,
                fontWeight = FontWeight.SemiBold,
            )
            BarisRingkasan("Belum terkirim", "${sync.unsentCount} catatan")
            BarisRingkasan("Belum masuk cadangan", "${sync.undurableCount} catatan")
            BarisRingkasan("Terakhir terkirim", teksUrutanTerkirim)
            BarisRingkasan("Terakhir dicadangkan", teksUrutanCadangan)
            BarisRingkasan("Sinkron terakhir", teksWaktuTerakhir)
        }

        // Penjelasan singkat dengan bahasa manusia yang alami.
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(AtaColors.SurfaceSubtle)
                .border(1.dp, AtaColors.Border, RoundedCornerShape(12.dp))
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                text = "Apa bedanya?",
                color = AtaColors.Ink,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = "Terkirim artinya catatan sudah sampai ke server. Masuk cadangan artinya sudah ikut tersimpan di salinan cadangan pusat, jadi tetap aman walau server sedang bermasalah. Selama belum ada yang masuk cadangan, semua transaksi tetap disimpan utuh di HP dan tidak akan dihapus.",
                color = AtaColors.Muted,
                fontSize = 12.sp,
                lineHeight = 18.sp,
            )
        }

        Spacer(modifier = Modifier.height(4.dp))
        Text(
            text = "Versi inti $versiCore",
            color = AtaColors.Muted,
            fontSize = 11.sp,
        )
    }
}
