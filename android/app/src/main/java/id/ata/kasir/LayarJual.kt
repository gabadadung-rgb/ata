package id.ata.kasir

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.ata_ffi.FfiCartLineView
import uniffi.ata_ffi.FfiCartView
import uniffi.ata_ffi.FfiHeldCartSummary
import uniffi.ata_ffi.FfiSearchItemView
import uniffi.ata_ffi.FfiViewState

private const val SATU_BARANG_MILLI: Long = 1_000L

/**
 * Layar Jual (tugas 2.3–2.4) dengan tata letak terbagi (split):
 * - Bagian cari barang & pindai barcode dibuat ringkas agar mudah diklik tanpa menggulir jauh.
 * - Area keranjang dibuat lebih besar dan dominan, dengan tombol utama Bayar selalu terlihat.
 *
 * UI tidak menghitung subtotal, diskon, pajak, atau total; seluruh angka dibaca dari `ata-core`.
 */
@Composable
internal fun LayarJual(
    state: FfiViewState,
    sibuk: Boolean,
    pesanError: String?,
    versiCore: String,
    onMuatDaftarAwal: () -> Unit,
    onPindaiBarcode: (String) -> Unit,
    onCariProduk: (String, UInt) -> Unit,
    onTambahProduk: (ByteArray) -> Unit,
    onUbahJumlah: (Long, Long, Long) -> Unit,
    onHapusBaris: (Long, Long) -> Unit,
    onTahanKeranjang: (ByteArray, Long) -> Unit,
    onLanjutkanKeranjang: (ByteArray, Long) -> Unit,
    onBatalkanKeranjang: (ByteArray, Long) -> Unit,
    onBayar: () -> Unit,
    onLogout: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var teksBarcode by remember { mutableStateOf("") }
    var teksCari by remember(state.search.query) { mutableStateOf(state.search.query) }
    var bukaKamera by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        if (state.search.items.isEmpty() && state.search.query.isEmpty()) {
            onMuatDaftarAwal()
        }
    }

    LaunchedEffect(teksCari) {
        kotlinx.coroutines.delay(120L)
        if (teksCari != state.search.query) {
            onCariProduk(teksCari, 0u)
        }
    }

    if (bukaKamera) {
        DialogPemindaiKamera(
            onBarcodeTerbaca = { kode ->
                bukaKamera = false
                teksBarcode = ""
                onPindaiBarcode(kode)
            },
            onTutup = { bukaKamera = false },
        )
    }

    BoxWithConstraints(
        modifier = modifier
            .fillMaxSize()
            .padding(horizontal = 14.dp, vertical = 10.dp),
    ) {
        val layarLebar = maxWidth >= 600.dp

        Column(
            modifier = Modifier.fillMaxSize(),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            HeaderJualRingkas(
                state = state,
                sibuk = sibuk,
                onLogout = onLogout,
            )

            if (pesanError != null) {
                BannerError(pesanError)
            }

            if (layarLebar) {
                // Tata letak 2 kolom berdampingan untuk tablet/layar lebar.
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Column(
                        modifier = Modifier
                            .weight(0.42f)
                            .fillMaxHeight(),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        PanelPindaiDanCari(
                            teksBarcode = teksBarcode,
                            onUbahBarcode = { teksBarcode = it },
                            onKirimBarcode = { kode ->
                                teksBarcode = ""
                                onPindaiBarcode(kode)
                            },
                            onBukaKamera = { bukaKamera = true },
                            teksCari = teksCari,
                            onUbahCari = { teksCari = it },
                            onCariProduk = onCariProduk,
                            state = state,
                            sibuk = sibuk,
                            onTambahProduk = onTambahProduk,
                            tinggiMaksHasil = null,
                            modifier = Modifier.weight(1f),
                        )

                        if (state.heldCarts.isNotEmpty()) {
                            BagianKeranjangDitahan(
                                heldCarts = state.heldCarts,
                                sibuk = sibuk,
                                onLanjutkan = onLanjutkanKeranjang,
                                onBatalkan = onBatalkanKeranjang,
                            )
                        }
                    }

                    PanelKeranjangDominan(
                        cart = state.cart,
                        sibuk = sibuk,
                        onUbahJumlah = onUbahJumlah,
                        onHapusBaris = onHapusBaris,
                        onTahanKeranjang = onTahanKeranjang,
                        onBatalkanKeranjang = onBatalkanKeranjang,
                        onBayar = onBayar,
                        modifier = Modifier
                            .weight(0.58f)
                            .fillMaxHeight(),
                    )
                }
            } else {
                // Tata letak atas-bawah terbagi untuk layar HP:
                // Atas ringkas (pindai + cari), tengah dominan (keranjang), bawah tetap (total + Bayar).
                PanelPindaiDanCari(
                    teksBarcode = teksBarcode,
                    onUbahBarcode = { teksBarcode = it },
                    onKirimBarcode = { kode ->
                        teksBarcode = ""
                        onPindaiBarcode(kode)
                    },
                    onBukaKamera = { bukaKamera = true },
                    teksCari = teksCari,
                    onUbahCari = { teksCari = it },
                    onCariProduk = onCariProduk,
                    state = state,
                    sibuk = sibuk,
                    onTambahProduk = onTambahProduk,
                    tinggiMaksHasil = 156.dp,
                    modifier = Modifier.fillMaxWidth(),
                )

                if (state.heldCarts.isNotEmpty()) {
                    BagianKeranjangDitahan(
                        heldCarts = state.heldCarts,
                        sibuk = sibuk,
                        onLanjutkan = onLanjutkanKeranjang,
                        onBatalkan = onBatalkanKeranjang,
                    )
                }

                PanelKeranjangDominan(
                    cart = state.cart,
                    sibuk = sibuk,
                    onUbahJumlah = onUbahJumlah,
                    onHapusBaris = onHapusBaris,
                    onTahanKeranjang = onTahanKeranjang,
                    onBatalkanKeranjang = onBatalkanKeranjang,
                    onBayar = onBayar,
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                )
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.Center,
            ) {
                FooterKeamanan(versiCore)
            }
        }
    }
}

@Composable
private fun HeaderJualRingkas(
    state: FfiViewState,
    sibuk: Boolean,
    onLogout: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = "Jual",
                    color = AtaColors.Ink,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.4).sp,
                )
                PillStatus(
                    teks = if (state.sync.online) "Online" else "Offline",
                    warnaBg = AtaColors.SurfaceSubtle,
                    warnaBorder = AtaColors.Border,
                    warnaTeks = AtaColors.Muted,
                    warnaTitik = if (state.sync.online) AtaColors.SuccessText else AtaColors.OfflineDot,
                )
            }
            Text(
                text = "${state.storeCode.ifBlank { "-" }} · ${state.cashier?.name ?: "-"} · Belum kirim: ${state.sync.unsentCount}",
                color = AtaColors.Muted,
                fontSize = 11.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Spacer(modifier = Modifier.width(8.dp))
        OutlinedButton(
            onClick = onLogout,
            enabled = !sibuk,
            shape = RoundedCornerShape(10.dp),
            border = BorderStroke(1.dp, AtaColors.BorderStrong),
            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
            modifier = Modifier.height(34.dp),
        ) {
            Text(text = "Keluar", color = AtaColors.Ink, fontSize = 12.sp, fontWeight = FontWeight.Medium)
        }
    }
}

@Composable
private fun PanelPindaiDanCari(
    teksBarcode: String,
    onUbahBarcode: (String) -> Unit,
    onKirimBarcode: (String) -> Unit,
    onBukaKamera: () -> Unit,
    teksCari: String,
    onUbahCari: (String) -> Unit,
    onCariProduk: (String, UInt) -> Unit,
    state: FfiViewState,
    sibuk: Boolean,
    onTambahProduk: (ByteArray) -> Unit,
    tinggiMaksHasil: Dp?,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(14.dp),
        color = AtaColors.White,
        border = BorderStroke(1.dp, AtaColors.Border),
        shadowElevation = 0.dp,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // Baris ringkas: input barcode + tombol Pindai + tombol Kamera sejajar satu baris.
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                OutlinedTextField(
                    value = teksBarcode,
                    onValueChange = onUbahBarcode,
                    placeholder = {
                        Text(
                            text = "Barcode",
                            color = AtaColors.SubtleText,
                            fontSize = 13.sp,
                        )
                    },
                    singleLine = true,
                    enabled = !sibuk,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    keyboardActions = KeyboardActions(
                        onSearch = {
                            val kode = teksBarcode.trim()
                            if (kode.isNotEmpty() && !sibuk) onKirimBarcode(kode)
                        },
                    ),
                    shape = RoundedCornerShape(10.dp),
                    colors = warnaFieldMatte(),
                    modifier = Modifier.weight(1f),
                )
                Button(
                    onClick = {
                        val kode = teksBarcode.trim()
                        if (kode.isNotEmpty()) onKirimBarcode(kode)
                    },
                    enabled = !sibuk && teksBarcode.trim().isNotEmpty(),
                    shape = RoundedCornerShape(10.dp),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AtaColors.Charcoal,
                        contentColor = AtaColors.White,
                        disabledContainerColor = AtaColors.DisabledBg,
                        disabledContentColor = AtaColors.DisabledText,
                    ),
                    elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
                    modifier = Modifier.height(48.dp),
                ) {
                    Text(text = "Pindai", fontSize = 12.sp, fontWeight = FontWeight.Medium)
                }
                OutlinedButton(
                    onClick = onBukaKamera,
                    enabled = !sibuk,
                    shape = RoundedCornerShape(10.dp),
                    border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                    modifier = Modifier.height(48.dp),
                ) {
                    Text(text = "Kamera", color = AtaColors.Ink, fontSize = 12.sp, fontWeight = FontWeight.Medium)
                }
            }

            // Kolom cari barang ringkas.
            OutlinedTextField(
                value = teksCari,
                onValueChange = onUbahCari,
                placeholder = {
                    Text(
                        text = "Cari nama atau SKU barang...",
                        color = AtaColors.SubtleText,
                        fontSize = 13.sp,
                    )
                },
                trailingIcon = {
                    if (teksCari.isNotEmpty()) {
                        OutlinedButton(
                            onClick = { onUbahCari("") },
                            shape = RoundedCornerShape(8.dp),
                            border = BorderStroke(1.dp, AtaColors.Border),
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp),
                            modifier = Modifier
                                .padding(end = 6.dp)
                                .height(28.dp),
                        ) {
                            Text(text = "Reset", color = AtaColors.Muted, fontSize = 11.sp)
                        }
                    }
                },
                singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(
                    onSearch = { onCariProduk(teksCari, 0u) },
                ),
                shape = RoundedCornerShape(10.dp),
                colors = warnaFieldMatte(),
                modifier = Modifier.fillMaxWidth(),
            )

            // Daftar hasil cari ringkas dengan gulir mandiri.
            val modifierDaftar = if (tinggiMaksHasil != null) {
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = tinggiMaksHasil)
                    .verticalScroll(rememberScrollState())
            } else {
                Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .verticalScroll(rememberScrollState())
            }

            if (state.search.items.isEmpty()) {
                Text(
                    text = "Tidak ada barang yang cocok.",
                    color = AtaColors.Muted,
                    fontSize = 12.sp,
                )
            } else {
                Column(
                    modifier = modifierDaftar,
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    state.search.items.forEach { item ->
                        BarisHasilCari(
                            item = item,
                            sibuk = sibuk,
                            onTambah = { onTambahProduk(item.productId) },
                        )
                    }
                }
            }

            val halamanSekarang = state.search.page
            if (halamanSekarang > 0u || state.search.hasNext) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    OutlinedButton(
                        onClick = {
                            if (halamanSekarang > 0u) {
                                onCariProduk(state.search.query, halamanSekarang - 1u)
                            }
                        },
                        enabled = !sibuk && halamanSekarang > 0u,
                        shape = RoundedCornerShape(8.dp),
                        border = BorderStroke(1.dp, AtaColors.BorderStrong),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                        modifier = Modifier.height(30.dp),
                    ) {
                        Text(text = "Prev", color = AtaColors.Ink, fontSize = 11.sp)
                    }
                    Text(
                        text = "Hal. ${halamanSekarang + 1u}",
                        color = AtaColors.Muted,
                        fontSize = 11.sp,
                    )
                    OutlinedButton(
                        onClick = { onCariProduk(state.search.query, halamanSekarang + 1u) },
                        enabled = !sibuk && state.search.hasNext,
                        shape = RoundedCornerShape(8.dp),
                        border = BorderStroke(1.dp, AtaColors.BorderStrong),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                        modifier = Modifier.height(30.dp),
                    ) {
                        Text(text = "Next", color = AtaColors.Ink, fontSize = 11.sp)
                    }
                }
            }
        }
    }
}

@Composable
private fun PanelKeranjangDominan(
    cart: FfiCartView?,
    sibuk: Boolean,
    onUbahJumlah: (Long, Long, Long) -> Unit,
    onHapusBaris: (Long, Long) -> Unit,
    onTahanKeranjang: (ByteArray, Long) -> Unit,
    onBatalkanKeranjang: (ByteArray, Long) -> Unit,
    onBayar: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(14.dp),
        color = AtaColors.White,
        border = BorderStroke(1.dp, AtaColors.Border),
        shadowElevation = 0.dp,
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    LabelBagian("KERANJANG")
                    if (cart != null && cart.lines.isNotEmpty()) {
                        PillStatus(
                            teks = "${cart.lines.size} barang",
                            warnaBg = AtaColors.SurfaceSubtle,
                            warnaBorder = AtaColors.Border,
                            warnaTeks = AtaColors.Ink,
                        )
                    }
                }
                if (cart != null && cart.lines.isNotEmpty()) {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        OutlinedButton(
                            onClick = { onTahanKeranjang(cart.cartId, cart.revision) },
                            enabled = !sibuk,
                            shape = RoundedCornerShape(8.dp),
                            border = BorderStroke(1.dp, AtaColors.BorderStrong),
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                            modifier = Modifier.height(30.dp),
                        ) {
                            Text(text = "Tahan", color = AtaColors.Ink, fontSize = 11.sp, fontWeight = FontWeight.Medium)
                        }
                        OutlinedButton(
                            onClick = { onBatalkanKeranjang(cart.cartId, cart.revision) },
                            enabled = !sibuk,
                            shape = RoundedCornerShape(8.dp),
                            border = BorderStroke(1.dp, AtaColors.ErrorBorder),
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                            modifier = Modifier.height(30.dp),
                        ) {
                            Text(text = "Batal", color = AtaColors.ErrorText, fontSize = 11.sp, fontWeight = FontWeight.Medium)
                        }
                    }
                }
            }

            HorizontalDivider(color = AtaColors.Border)

            if (cart == null || cart.lines.isEmpty()) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f),
                    verticalArrangement = Arrangement.Center,
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        text = "Keranjang masih kosong",
                        color = AtaColors.Ink,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                    )
                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = "Pindai barcode atau pilih barang dari daftar.",
                        color = AtaColors.Muted,
                        fontSize = 13.sp,
                    )
                }
            } else {
                // Area daftar barang keranjang dibuat besar dan bisa digulir mandiri.
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    cart.lines.forEachIndexed { idx, line ->
                        if (idx > 0) HorizontalDivider(color = AtaColors.Border)
                        BarisKeranjang(
                            line = line,
                            revision = cart.revision,
                            sibuk = sibuk,
                            onUbahJumlah = onUbahJumlah,
                            onHapusBaris = onHapusBaris,
                        )
                    }
                }
            }

            HorizontalDivider(color = AtaColors.Border)

            // Seluruh angka dibaca langsung dari `ata-core` tanpa dihitung ulang di UI.
            if (cart != null && cart.lines.isNotEmpty()) {
                if (cart.totalDiscount > 0L || cart.tax > 0L) {
                    BarisRingkasan("Subtotal", "Rp ${formatAngkaRibuan(cart.subtotal)}")
                    if (cart.totalDiscount > 0L) {
                        BarisRingkasan("Diskon", "- Rp ${formatAngkaRibuan(cart.totalDiscount)}")
                    }
                    if (cart.tax > 0L) {
                        BarisRingkasan("Pajak", "Rp ${formatAngkaRibuan(cart.tax)}")
                    }
                }
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = "Total",
                    color = AtaColors.Muted,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                )
                Text(
                    text = "Rp ${formatAngkaRibuan(cart?.total ?: 0L)}",
                    color = AtaColors.Ink,
                    fontSize = 22.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.4).sp,
                )
            }

            Button(
                onClick = onBayar,
                enabled = !sibuk && cart != null && cart.lines.isNotEmpty(),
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
                    .height(50.dp),
            ) {
                val labelTombol = if (cart != null && cart.lines.isNotEmpty()) {
                    "Bayar  ·  Rp ${formatAngkaRibuan(cart.total)}"
                } else {
                    "Bayar"
                }
                Text(
                    text = labelTombol,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }
    }
}

@Composable
private fun BarisKeranjang(
    line: FfiCartLineView,
    revision: Long,
    sibuk: Boolean,
    onUbahJumlah: (Long, Long, Long) -> Unit,
    onHapusBaris: (Long, Long) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.Top,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = line.name,
                    color = AtaColors.Ink,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = "Rp ${formatAngkaRibuan(line.unitPrice)}",
                    color = AtaColors.Muted,
                    fontSize = 12.sp,
                )
            }
            Spacer(modifier = Modifier.width(8.dp))
            Text(
                text = "Rp ${formatAngkaRibuan(line.lineTotal)}",
                color = AtaColors.Ink,
                fontSize = 15.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedButton(
                    onClick = {
                        if (line.qtyMilli > SATU_BARANG_MILLI) {
                            onUbahJumlah(line.lineNo, line.qtyMilli - SATU_BARANG_MILLI, revision)
                        } else {
                            onHapusBaris(line.lineNo, revision)
                        }
                    },
                    enabled = !sibuk,
                    shape = RoundedCornerShape(8.dp),
                    border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                    modifier = Modifier.height(34.dp),
                ) {
                    Text(text = "−", color = AtaColors.Ink, fontSize = 16.sp)
                }
                Text(
                    text = formatQtyMilli(line.qtyMilli),
                    color = AtaColors.Ink,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                OutlinedButton(
                    onClick = {
                        onUbahJumlah(line.lineNo, line.qtyMilli + SATU_BARANG_MILLI, revision)
                    },
                    enabled = !sibuk,
                    shape = RoundedCornerShape(8.dp),
                    border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                    modifier = Modifier.height(34.dp),
                ) {
                    Text(text = "+", color = AtaColors.Ink, fontSize = 16.sp)
                }
            }

            OutlinedButton(
                onClick = { onHapusBaris(line.lineNo, revision) },
                enabled = !sibuk,
                shape = RoundedCornerShape(8.dp),
                border = BorderStroke(1.dp, AtaColors.ErrorBorder),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                modifier = Modifier.height(34.dp),
            ) {
                Text(text = "Hapus", color = AtaColors.ErrorText, fontSize = 11.sp)
            }
        }
    }
}

@Composable
private fun BagianKeranjangDitahan(
    heldCarts: List<FfiHeldCartSummary>,
    sibuk: Boolean,
    onLanjutkan: (ByteArray, Long) -> Unit,
    onBatalkan: (ByteArray, Long) -> Unit,
) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
        color = AtaColors.SurfaceSubtle,
        border = BorderStroke(1.dp, AtaColors.Border),
    ) {
        Column(
            modifier = Modifier.padding(10.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            LabelBagian("DITAHAN (${heldCarts.size})")
            heldCarts.forEachIndexed { idx, held ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = "#${idx + 1} · ${held.lineCount} brg · Rp ${formatAngkaRibuan(held.total)}",
                        color = AtaColors.Ink,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                        modifier = Modifier.weight(1f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Button(
                            onClick = { onLanjutkan(held.cartId, held.revision) },
                            enabled = !sibuk,
                            shape = RoundedCornerShape(8.dp),
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = AtaColors.Charcoal,
                                contentColor = AtaColors.White,
                            ),
                            elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
                            modifier = Modifier.height(30.dp),
                        ) {
                            Text(text = "Lanjut", fontSize = 11.sp)
                        }
                        OutlinedButton(
                            onClick = { onBatalkan(held.cartId, held.revision) },
                            enabled = !sibuk,
                            shape = RoundedCornerShape(8.dp),
                            border = BorderStroke(1.dp, AtaColors.ErrorBorder),
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp),
                            modifier = Modifier.height(30.dp),
                        ) {
                            Text(text = "Hapus", color = AtaColors.ErrorText, fontSize = 11.sp)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun BarisHasilCari(
    item: FfiSearchItemView,
    sibuk: Boolean,
    onTambah: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(AtaColors.SurfaceInput)
            .border(BorderStroke(1.dp, AtaColors.Border), RoundedCornerShape(10.dp))
            .padding(horizontal = 10.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = item.name,
                color = AtaColors.Ink,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val teksHarga = item.price?.let { "Rp ${formatAngkaRibuan(it)}" } ?: "Belum ada harga"
            Text(
                text = "${item.sku} · $teksHarga",
                color = AtaColors.Muted,
                fontSize = 11.sp,
            )
        }
        Spacer(modifier = Modifier.width(8.dp))
        Button(
            onClick = onTambah,
            enabled = !sibuk && item.price != null,
            shape = RoundedCornerShape(8.dp),
            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
            colors = ButtonDefaults.buttonColors(
                containerColor = AtaColors.Charcoal,
                contentColor = AtaColors.White,
                disabledContainerColor = AtaColors.DisabledBg,
                disabledContentColor = AtaColors.DisabledText,
            ),
            elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
            modifier = Modifier.height(34.dp),
        ) {
            Text(text = "+", fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
        }
    }
}

@Composable
private fun LabelBagian(teks: String) {
    Text(
        text = teks,
        color = AtaColors.Muted,
        fontSize = 11.sp,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = 0.8.sp,
    )
}

/**
 * Hanya pemformatan teks jumlah barang dari perseribu (`1000` -> `1`, `1500` -> `1,5`).
 */
internal fun formatQtyMilli(qtyMilli: Long): String {
    val utuh = qtyMilli / 1_000L
    val sisa = (qtyMilli % 1_000L).let { if (it < 0L) -it else it }
    if (sisa == 0L) return utuh.toString()
    val pecahan = sisa.toString().padStart(3, '0').trimEnd('0')
    return "$utuh,$pecahan"
}
