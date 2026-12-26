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
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.ata_ffi.FfiCartLineView
import uniffi.ata_ffi.FfiCartView
import uniffi.ata_ffi.FfiHeldCartSummary
import uniffi.ata_ffi.FfiSearchItemView
import uniffi.ata_ffi.FfiViewState

private const val SATU_BARANG_MILLI: Long = 1_000L

/**
 * Layar Jual (tugas 2.3): pindai barcode, cari barang, keranjang, dan tahan/lanjut/batal.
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
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    text = "Jual",
                    color = AtaColors.Ink,
                    fontSize = 24.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.5).sp,
                )
                Text(
                    text = "Kasir: ${state.cashier?.name ?: "-"}",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                )
            }
            PillStatus(
                teks = "Belum terkirim: ${state.sync.unsentCount}",
                warnaBg = AtaColors.SurfaceSubtle,
                warnaBorder = AtaColors.Border,
                warnaTeks = AtaColors.Ink,
            )
        }

        if (pesanError != null) {
            BannerError(pesanError)
        }

        // 1. Bagian pindai barcode (ketik manual / scanner USB-Bluetooth / kamera offline)
        KartuUtama {
            LabelBagian("PINDAI BARCODE")
            OutlinedTextField(
                value = teksBarcode,
                onValueChange = { teksBarcode = it },
                placeholder = {
                    Text(
                        text = "Scan atau ketik kode barcode",
                        color = AtaColors.SubtleText,
                    )
                },
                singleLine = true,
                enabled = !sibuk,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(
                    onSearch = {
                        val kode = teksBarcode.trim()
                        if (kode.isNotEmpty() && !sibuk) {
                            teksBarcode = ""
                            onPindaiBarcode(kode)
                        }
                    },
                ),
                shape = RoundedCornerShape(12.dp),
                colors = warnaFieldMatte(),
                modifier = Modifier.fillMaxWidth(),
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Button(
                    onClick = {
                        val kode = teksBarcode.trim()
                        if (kode.isNotEmpty()) {
                            teksBarcode = ""
                            onPindaiBarcode(kode)
                        }
                    },
                    enabled = !sibuk && teksBarcode.trim().isNotEmpty(),
                    shape = RoundedCornerShape(12.dp),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AtaColors.Charcoal,
                        contentColor = AtaColors.White,
                        disabledContainerColor = AtaColors.DisabledBg,
                        disabledContentColor = AtaColors.DisabledText,
                    ),
                    elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
                    modifier = Modifier
                        .weight(1f)
                        .height(46.dp),
                ) {
                    Text(text = "Pindai", fontSize = 14.sp, fontWeight = FontWeight.Medium)
                }
                OutlinedButton(
                    onClick = { bukaKamera = true },
                    enabled = !sibuk,
                    shape = RoundedCornerShape(12.dp),
                    border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    colors = ButtonDefaults.outlinedButtonColors(
                        contentColor = AtaColors.Ink,
                        disabledContentColor = AtaColors.DisabledText,
                    ),
                    modifier = Modifier
                        .weight(1f)
                        .height(46.dp),
                ) {
                    Text(text = "Kamera", fontSize = 14.sp, fontWeight = FontWeight.Medium)
                }
            }
        }

        // 2. Bagian keranjang aktif
        BagianKeranjang(
            cart = state.cart,
            sibuk = sibuk,
            onUbahJumlah = onUbahJumlah,
            onHapusBaris = onHapusBaris,
            onTahanKeranjang = onTahanKeranjang,
            onBatalkanKeranjang = onBatalkanKeranjang,
        )

        // 3. Bagian keranjang ditahan (held_carts)
        if (state.heldCarts.isNotEmpty()) {
            BagianKeranjangDitahan(
                heldCarts = state.heldCarts,
                sibuk = sibuk,
                onLanjutkan = onLanjutkanKeranjang,
                onBatalkan = onBatalkanKeranjang,
            )
        }

        // 4. Bagian cari barang (nama atau SKU) berhalaman
        KartuUtama {
            LabelBagian("CARI BARANG")
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedTextField(
                    value = teksCari,
                    onValueChange = { teksCari = it },
                    placeholder = {
                        Text(
                            text = "Nama atau SKU barang",
                            color = AtaColors.SubtleText,
                        )
                    },
                    singleLine = true,
                    enabled = !sibuk,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    keyboardActions = KeyboardActions(
                        onSearch = {
                            if (!sibuk) onCariProduk(teksCari, 0u)
                        },
                    ),
                    shape = RoundedCornerShape(12.dp),
                    colors = warnaFieldMatte(),
                    modifier = Modifier.weight(1f),
                )
                Button(
                    onClick = { onCariProduk(teksCari, 0u) },
                    enabled = !sibuk,
                    shape = RoundedCornerShape(12.dp),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = AtaColors.Charcoal,
                        contentColor = AtaColors.White,
                        disabledContainerColor = AtaColors.DisabledBg,
                        disabledContentColor = AtaColors.DisabledText,
                    ),
                    elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
                    modifier = Modifier.height(52.dp),
                ) {
                    Text(text = "Cari", fontSize = 14.sp, fontWeight = FontWeight.Medium)
                }
            }

            if (state.search.items.isEmpty()) {
                Text(
                    text = "Tidak ada barang yang cocok.",
                    color = AtaColors.Muted,
                    fontSize = 13.sp,
                )
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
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
                        shape = RoundedCornerShape(10.dp),
                        border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    ) {
                        Text(text = "Sebelumnya", color = AtaColors.Ink, fontSize = 13.sp)
                    }
                    Text(
                        text = "Hal. ${halamanSekarang + 1u}",
                        color = AtaColors.Muted,
                        fontSize = 12.sp,
                    )
                    OutlinedButton(
                        onClick = { onCariProduk(state.search.query, halamanSekarang + 1u) },
                        enabled = !sibuk && state.search.hasNext,
                        shape = RoundedCornerShape(10.dp),
                        border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    ) {
                        Text(text = "Berikutnya", color = AtaColors.Ink, fontSize = 13.sp)
                    }
                }
            }
        }

        TombolSekunder(
            teks = "Keluar (Logout)",
            enabled = !sibuk,
            onClick = onLogout,
        )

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
private fun BagianKeranjang(
    cart: FfiCartView?,
    sibuk: Boolean,
    onUbahJumlah: (Long, Long, Long) -> Unit,
    onHapusBaris: (Long, Long) -> Unit,
    onTahanKeranjang: (ByteArray, Long) -> Unit,
    onBatalkanKeranjang: (ByteArray, Long) -> Unit,
) {
    KartuUtama {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            LabelBagian("KERANJANG")
            if (cart != null) {
                Text(
                    text = "${cart.lines.size} baris",
                    color = AtaColors.Muted,
                    fontSize = 12.sp,
                )
            }
        }

        if (cart == null || cart.lines.isEmpty()) {
            Text(
                text = "Keranjang masih kosong. Pindai barcode atau pilih barang dari daftar.",
                color = AtaColors.Muted,
                fontSize = 13.sp,
            )
            return@KartuUtama
        }

        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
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

        HorizontalDivider(color = AtaColors.Border)

        // Seluruh angka di bawah dibaca langsung dari `ata-core` tanpa dihitung ulang di UI.
        BarisRingkasan("Subtotal", "Rp ${formatAngkaRibuan(cart.subtotal)}")
        if (cart.totalDiscount > 0L) {
            BarisRingkasan("Diskon", "- Rp ${formatAngkaRibuan(cart.totalDiscount)}")
        }
        if (cart.tax > 0L) {
            BarisRingkasan("Pajak", "Rp ${formatAngkaRibuan(cart.tax)}")
        }
        BarisRingkasan(
            label = "Total",
            nilai = "Rp ${formatAngkaRibuan(cart.total)}",
            tebal = true,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            OutlinedButton(
                onClick = { onTahanKeranjang(cart.cartId, cart.revision) },
                enabled = !sibuk,
                shape = RoundedCornerShape(12.dp),
                border = BorderStroke(1.dp, AtaColors.BorderStrong),
                modifier = Modifier
                    .weight(1f)
                    .height(44.dp),
            ) {
                Text(
                    text = "Tahan",
                    color = AtaColors.Ink,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
            OutlinedButton(
                onClick = { onBatalkanKeranjang(cart.cartId, cart.revision) },
                enabled = !sibuk,
                shape = RoundedCornerShape(12.dp),
                border = BorderStroke(1.dp, AtaColors.ErrorBorder),
                modifier = Modifier
                    .weight(1f)
                    .height(44.dp),
            ) {
                Text(
                    text = "Batalkan",
                    color = AtaColors.ErrorText,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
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
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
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
                fontSize = 14.sp,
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
                    modifier = Modifier.height(36.dp),
                ) {
                    Text(text = "−", color = AtaColors.Ink, fontSize = 16.sp)
                }
                Text(
                    text = formatQtyMilli(line.qtyMilli),
                    color = AtaColors.Ink,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                )
                OutlinedButton(
                    onClick = {
                        onUbahJumlah(line.lineNo, line.qtyMilli + SATU_BARANG_MILLI, revision)
                    },
                    enabled = !sibuk,
                    shape = RoundedCornerShape(8.dp),
                    border = BorderStroke(1.dp, AtaColors.BorderStrong),
                    modifier = Modifier.height(36.dp),
                ) {
                    Text(text = "+", color = AtaColors.Ink, fontSize = 16.sp)
                }
            }

            OutlinedButton(
                onClick = { onHapusBaris(line.lineNo, revision) },
                enabled = !sibuk,
                shape = RoundedCornerShape(8.dp),
                border = BorderStroke(1.dp, AtaColors.ErrorBorder),
                modifier = Modifier.height(36.dp),
            ) {
                Text(text = "Hapus", color = AtaColors.ErrorText, fontSize = 12.sp)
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
    KartuUtama {
        LabelBagian("KERANJANG DITAHAN (${heldCarts.size})")
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            heldCarts.forEachIndexed { idx, held ->
                Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(12.dp),
                    color = AtaColors.SurfaceSubtle,
                    border = BorderStroke(1.dp, AtaColors.Border),
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "Tahanan #${idx + 1} · ${held.lineCount} baris",
                                color = AtaColors.Ink,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Medium,
                            )
                            Text(
                                text = "Rp ${formatAngkaRibuan(held.total)}",
                                color = AtaColors.Muted,
                                fontSize = 12.sp,
                            )
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Button(
                                onClick = { onLanjutkan(held.cartId, held.revision) },
                                enabled = !sibuk,
                                shape = RoundedCornerShape(8.dp),
                                colors = ButtonDefaults.buttonColors(
                                    containerColor = AtaColors.Charcoal,
                                    contentColor = AtaColors.White,
                                ),
                                elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
                                modifier = Modifier.height(36.dp),
                            ) {
                                Text(text = "Lanjutkan", fontSize = 12.sp)
                            }
                            OutlinedButton(
                                onClick = { onBatalkan(held.cartId, held.revision) },
                                enabled = !sibuk,
                                shape = RoundedCornerShape(8.dp),
                                border = BorderStroke(1.dp, AtaColors.ErrorBorder),
                                modifier = Modifier.height(36.dp),
                            ) {
                                Text(text = "Hapus", color = AtaColors.ErrorText, fontSize = 12.sp)
                            }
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
            .clip(RoundedCornerShape(12.dp))
            .background(AtaColors.SurfaceInput)
            .border(BorderStroke(1.dp, AtaColors.Border), RoundedCornerShape(12.dp))
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = item.name,
                color = AtaColors.Ink,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val teksHarga = item.price?.let { "Rp ${formatAngkaRibuan(it)}" } ?: "Belum ada harga"
            Text(
                text = "${item.sku}  ·  $teksHarga",
                color = AtaColors.Muted,
                fontSize = 12.sp,
            )
        }
        Spacer(modifier = Modifier.width(8.dp))
        Button(
            onClick = onTambah,
            enabled = !sibuk && item.price != null,
            shape = RoundedCornerShape(10.dp),
            colors = ButtonDefaults.buttonColors(
                containerColor = AtaColors.Charcoal,
                contentColor = AtaColors.White,
                disabledContainerColor = AtaColors.DisabledBg,
                disabledContentColor = AtaColors.DisabledText,
            ),
            elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
            modifier = Modifier.height(38.dp),
        ) {
            Text(text = "Tambah", fontSize = 12.sp, fontWeight = FontWeight.Medium)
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
private fun formatQtyMilli(qtyMilli: Long): String {
    val utuh = qtyMilli / 1_000L
    val sisa = (qtyMilli % 1_000L).let { if (it < 0L) -it else it }
    if (sisa == 0L) return utuh.toString()
    val pecahan = sisa.toString().padStart(3, '0').trimEnd('0')
    return "$utuh,$pecahan"
}
