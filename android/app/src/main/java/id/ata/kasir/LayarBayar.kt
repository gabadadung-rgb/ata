package id.ata.kasir

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import uniffi.ata_ffi.FfiCartView
import uniffi.ata_ffi.FfiPaymentView
import uniffi.ata_ffi.FfiReceiptLineView
import uniffi.ata_ffi.FfiViewState

private val FORMAT_WAKTU_STRUK: DateTimeFormatter = DateTimeFormatter.ofPattern("dd MMM yyyy, HH:mm")

/**
 * Layar Bayar & Struk di layar (tugas 2.4).
 *
 * UI tidak menghitung subtotal, diskon, pajak, total, atau kembalian.
 * Seluruh angka dibaca langsung dari `ata-core` (`FfiCartView` dan `FfiPaymentView`).
 */
@Composable
internal fun LayarBayar(
    state: FfiViewState,
    sibuk: Boolean,
    pesanError: String?,
    versiCore: String,
    onBayarTunai: (ByteArray, Long, String) -> Unit,
    onKembaliKeJual: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val payment = state.payment
    val cart = state.cart

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 18.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        HeaderMerek(
            online = state.sync.online,
            storeCode = state.storeCode,
            deviceCode = state.deviceCode,
            labelStatusKustom = if (payment != null) "Lunas" else "Tunai",
            statusPositif = payment != null,
        )

        if (payment != null) {
            TampilanStruk(
                state = state,
                payment = payment,
                sibuk = sibuk,
                pesanError = pesanError,
                onTransaksiBaru = onKembaliKeJual,
            )
        } else {
            TampilanInputBayar(
                cart = cart,
                sibuk = sibuk,
                pesanError = pesanError,
                onBayarTunai = onBayarTunai,
                onKembaliKeJual = onKembaliKeJual,
            )
        }

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 4.dp, bottom = 8.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            FooterKeamanan(versiCore)
        }
    }
}

@Composable
private fun TampilanInputBayar(
    cart: FfiCartView?,
    sibuk: Boolean,
    pesanError: String?,
    onBayarTunai: (ByteArray, Long, String) -> Unit,
    onKembaliKeJual: () -> Unit,
) {
    var teksUang by remember(cart?.cartId?.contentHashCode()) { mutableStateOf("") }

    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = "Bayar tunai",
            color = AtaColors.Ink,
            fontSize = 24.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = (-0.5).sp,
        )
        Text(
            text = "Masukkan uang yang diterima. Kembalian dihitung oleh sistem inti.",
            color = AtaColors.Muted,
            fontSize = 13.sp,
        )
    }

    if (cart == null || cart.lines.isEmpty()) {
        KartuUtama {
            BannerError("Tidak ada keranjang aktif untuk dibayar.")
            TombolSekunder(
                teks = "Kembali ke Jual",
                enabled = !sibuk,
                onClick = onKembaliKeJual,
            )
        }
        return
    }

    KartuUtama {
        Text(
            text = "RINGKASAN TAGIHAN",
            color = AtaColors.Muted,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = 0.8.sp,
        )

        BarisRingkasan("Jumlah baris", "${cart.lines.size} barang")
        BarisRingkasan("Subtotal", "Rp ${formatAngkaRibuan(cart.subtotal)}")
        if (cart.totalDiscount > 0L) {
            BarisRingkasan("Diskon", "- Rp ${formatAngkaRibuan(cart.totalDiscount)}")
        }
        if (cart.tax > 0L) {
            BarisRingkasan("Pajak", "Rp ${formatAngkaRibuan(cart.tax)}")
        }
        HorizontalDivider(color = AtaColors.Border)

        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(12.dp),
            color = AtaColors.SurfaceSubtle,
            border = BorderStroke(1.dp, AtaColors.Border),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = "Total tagihan",
                    color = AtaColors.Muted,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                )
                Text(
                    text = "Rp ${formatAngkaRibuan(cart.total)}",
                    color = AtaColors.Ink,
                    fontSize = 22.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.4).sp,
                )
            }
        }

        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                text = "UANG DITERIMA (RUPIAH)",
                color = AtaColors.Muted,
                fontSize = 11.sp,
                fontWeight = FontWeight.SemiBold,
                letterSpacing = 0.8.sp,
            )
            OutlinedTextField(
                value = teksUang,
                onValueChange = { input ->
                    if (input.all { it.isDigit() }) {
                        teksUang = input
                    }
                },
                prefix = {
                    Text(
                        text = "Rp ",
                        color = AtaColors.Muted,
                        fontWeight = FontWeight.Medium,
                    )
                },
                placeholder = {
                    Text(
                        text = formatAngkaRibuan(cart.total),
                        color = AtaColors.SubtleText,
                    )
                },
                singleLine = true,
                enabled = !sibuk,
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.Number,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(
                    onDone = {
                        if (!sibuk && teksUang.isNotEmpty()) {
                            onBayarTunai(cart.cartId, cart.revision, teksUang)
                        }
                    },
                ),
                shape = RoundedCornerShape(12.dp),
                colors = warnaFieldMatte(),
                modifier = Modifier.fillMaxWidth(),
            )

            // Hanya menyalin nilai bulat cart.total dari ata-core tanpa perhitungan di UI.
            OutlinedButton(
                onClick = { teksUang = cart.total.toString() },
                enabled = !sibuk,
                shape = RoundedCornerShape(10.dp),
                border = BorderStroke(1.dp, AtaColors.BorderStrong),
                modifier = Modifier.height(40.dp),
            ) {
                Text(
                    text = "Uang pas (Rp ${formatAngkaRibuan(cart.total)})",
                    color = AtaColors.Ink,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
        }

        if (pesanError != null) {
            BannerError(pesanError)
        }

        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Button(
                onClick = { onBayarTunai(cart.cartId, cart.revision, teksUang) },
                enabled = !sibuk && teksUang.isNotEmpty(),
                shape = RoundedCornerShape(12.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = AtaColors.Charcoal,
                    contentColor = AtaColors.White,
                    disabledContainerColor = AtaColors.DisabledBg,
                    disabledContentColor = AtaColors.DisabledText,
                ),
                elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(52.dp),
            ) {
                if (sibuk) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(18.dp),
                        strokeWidth = 2.dp,
                        color = AtaColors.White,
                    )
                } else {
                    Text(
                        text = "Bayar Tunai",
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }

            TombolSekunder(
                teks = "Kembali ke Jual",
                enabled = !sibuk,
                onClick = onKembaliKeJual,
            )
        }
    }
}

@Composable
private fun TampilanStruk(
    state: FfiViewState,
    payment: FfiPaymentView,
    sibuk: Boolean,
    pesanError: String?,
    onTransaksiBaru: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = "Pembayaran selesai",
            color = AtaColors.Ink,
            fontSize = 24.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = (-0.5).sp,
        )
        Text(
            text = "Struk telah disimpan ke database lokal perangkat ini.",
            color = AtaColors.Muted,
            fontSize = 13.sp,
        )
    }

    if (payment.alreadyPaid) {
        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(10.dp),
            color = AtaColors.SurfaceSubtle,
            border = BorderStroke(1.dp, AtaColors.BorderStrong),
        ) {
            Text(
                text = "Transaksi ini sudah pernah dibayar sebelumnya. Sistem menampilkan struk yang sama (tidak tercatat ganda).",
                color = AtaColors.Ink,
                fontSize = 12.sp,
                lineHeight = 18.sp,
                modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            )
        }
    }

    if (pesanError != null) {
        BannerError(pesanError)
    }

    // Kartu struk monokrom yang bersih. Seluruh nominal langsung dari `FfiPaymentView`.
    KartuUtama {
        Column(
            modifier = Modifier.fillMaxWidth(),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                text = state.storeCode.ifBlank { "TOKO" },
                color = AtaColors.Ink,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = "Perangkat ${state.deviceCode.ifBlank { "-" }}  ·  Kasir: ${state.cashier?.name ?: "-"}",
                color = AtaColors.Muted,
                fontSize = 12.sp,
            )
            Text(
                text = formatWaktuStruk(payment.createdAtMs),
                color = AtaColors.SubtleText,
                fontSize = 12.sp,
            )
        }

        HorizontalDivider(color = AtaColors.Border)

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = "No. Struk",
                color = AtaColors.Muted,
                fontSize = 12.sp,
            )
            Text(
                text = payment.receiptNo,
                color = AtaColors.Ink,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }

        HorizontalDivider(color = AtaColors.Border)

        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            payment.lines.forEach { line ->
                BarisStruk(line)
            }
        }

        HorizontalDivider(color = AtaColors.Border)

        BarisRingkasan(
            label = "Total",
            nilai = "Rp ${formatAngkaRibuan(payment.total)}",
            tebal = true,
        )
        BarisRingkasan(
            label = "Tunai diterima",
            nilai = "Rp ${formatAngkaRibuan(payment.paid)}",
        )

        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(12.dp),
            color = AtaColors.SuccessBg,
            border = BorderStroke(1.dp, AtaColors.SuccessBorder),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 14.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = "Kembalian",
                    color = AtaColors.SuccessText,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                )
                Text(
                    text = "Rp ${formatAngkaRibuan(payment.changeDue)}",
                    color = AtaColors.SuccessText,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(10.dp))
                .background(AtaColors.SurfaceInput)
                .border(BorderStroke(1.dp, AtaColors.Border), RoundedCornerShape(10.dp))
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = "Antrean cetak menunggu",
                color = AtaColors.Muted,
                fontSize = 12.sp,
            )
            PillStatus(
                teks = "${state.printQueue.size} struk",
                warnaBg = AtaColors.White,
                warnaBorder = AtaColors.Border,
                warnaTeks = AtaColors.Ink,
            )
        }

        Button(
            onClick = onTransaksiBaru,
            enabled = !sibuk,
            shape = RoundedCornerShape(12.dp),
            colors = ButtonDefaults.buttonColors(
                containerColor = AtaColors.Charcoal,
                contentColor = AtaColors.White,
                disabledContainerColor = AtaColors.DisabledBg,
                disabledContentColor = AtaColors.DisabledText,
            ),
            elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
            modifier = Modifier
                .fillMaxWidth()
                .height(52.dp),
        ) {
            Text(
                text = "Transaksi Baru",
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
            )
        }
    }
}

@Composable
private fun BarisStruk(line: FfiReceiptLineView) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.Top,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = line.name,
                color = AtaColors.Ink,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Spacer(modifier = Modifier.width(8.dp))
            Text(
                text = "Rp ${formatAngkaRibuan(line.lineTotal)}",
                color = AtaColors.Ink,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
            )
        }
        Text(
            text = "${formatQtyMilli(line.qtyMilli)} × Rp ${formatAngkaRibuan(line.unitPrice)}" +
                if (line.discount > 0L) "  ·  Diskon Rp ${formatAngkaRibuan(line.discount)}" else "",
            color = AtaColors.Muted,
            fontSize = 12.sp,
        )
    }
}

private fun formatWaktuStruk(epochMs: Long): String {
    return try {
        Instant.ofEpochMilli(epochMs)
            .atZone(ZoneId.systemDefault())
            .format(FORMAT_WAKTU_STRUK)
    } catch (_: Throwable) {
        "-"
    }
}
