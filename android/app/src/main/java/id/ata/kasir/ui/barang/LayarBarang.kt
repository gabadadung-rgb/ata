package id.ata.kasir.ui.barang

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.SatuanTambahanUi
import id.ata.kasir.ui.komponen.FooterTerenkripsi
import id.ata.kasir.ui.komponen.LogoAta
import id.ata.kasir.ui.komponen.NavigasiBawahAta
import id.ata.kasir.ui.komponen.TitikStatusKoneksi
import id.ata.kasir.ui.theme.AtaAmberBg
import id.ata.kasir.ui.theme.AtaAmberBorder
import id.ata.kasir.ui.theme.AtaAmberText
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaEmerald
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSlateMuted
import id.ata.kasir.ui.theme.AtaSurfaceSoft
import id.ata.kasir.ui.theme.PlusJakartaSans
import uniffi.ata_ffi.FfiBarangDenganSatuanView
import uniffi.ata_ffi.FfiBarisRiwayatHarga
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiViewState

/**
 * Layar Kelola Barang (khusus Pemilik), responsif potrait dan lanskap (`PR 1b` + `PR 1c`).
 *
 * UI tipis: seluruh daftar satuan, kategori, avatar, pencarian, validasi, konversi pecahan,
 * SKU pendek acak, peringatan nama sama, sesi PIN 5 menit, panjang PIN, ubah/arsip/riwayat harga,
 * dan enkripsi `harga_beli` write-only berasal dari `ata-core`.
 */
@Composable
fun LayarBarang(
    viewState: FfiViewState,
    daftarBarang: List<FfiBarangDenganSatuanView>,
    daftarSatuan: List<String>,
    daftarKategori: List<String>,
    daftarAvatar: List<String>,
    labelSatuanLainnya: String,
    petunjukSesiPin: String,
    panjangPinResmi: Int,
    sesiKelolaBarangAktif: Boolean,
    peringatanNamaSama: String?,
    riwayatHargaAktif: List<FfiBarisRiwayatHarga>,
    dataTerenkripsi: Boolean,
    modeLatihanAktif: Boolean,
    pesanError: String?,
    pesanSukses: String?,
    formatRupiah: (Long) -> String,
    formatDigitRupiah: (String) -> String,
    onCariBarang: (String) -> Unit,
    onSimpanBarang: (
        nama: String,
        kategori: String,
        avatarSimbol: String,
        hargaJualDigit: String,
        hargaGrosirDigit: String,
        hargaBeliDigit: String,
        satuan: String,
        barcode: String,
        skuOpsional: String,
        bolehPecahanDasar: Boolean,
        satuanTambahan: List<SatuanTambahanUi>,
        pin: String,
        konfirmasiNamaSama: Boolean,
    ) -> Boolean,
    onBukaRiwayatHarga: (ByteArray) -> Unit,
    onUbahBarang: (
        productId: ByteArray,
        nama: String,
        sku: String,
        kategori: String,
        avatar: String,
        barcode: String,
        hargaJual: String,
        hargaGrosir: String,
        alasan: String,
        pin: String,
    ) -> Boolean,
    onUbahHargaCepat: (
        productId: ByteArray,
        hargaBaru: String,
        grosirBaru: String,
        alasan: String,
        pin: String,
    ) -> Boolean,
    onAturArsipBarang: (
        productId: ByteArray,
        arsipkan: Boolean,
        alasan: String,
        pin: String,
    ) -> Boolean,
    onHapusPesan: () -> Unit,
    onPilihLayar: (FfiScreen) -> Unit,
    fiturState: id.ata.kasir.KeadaanFiturInventory = id.ata.kasir.KeadaanFiturInventory(),
    onBukaStok: (ByteArray) -> Unit = {},
    onCatatMutasiStok: (ByteArray, String, String, String, String) -> Unit = { _, _, _, _, _ -> },
    onAturStokMinimum: (ByteArray, String, String) -> Unit = { _, _, _ -> },
    onKirimScanBarcode: (String, (String) -> Unit) -> Unit = { _, _ -> },
    onEksporCsv: () -> Unit = {},
    onImporCsv: (String, String) -> Unit = { _, _ -> },
    onTerbitkanKode: (String) -> Unit = {},
    onBuatCadangan: (String) -> ByteArray? = { null },
    onPulihkanCadanganBytes: (ByteArray, String) -> Unit = { _, _ -> },
    onTutupDialogKode: () -> Unit = {},
    onMuatKaryawan: () -> Unit = {},
    onTambahKaryawan: (String, String, String, String) -> Unit = { _, _, _, _ -> },
    onAturIzinKaryawan: (ByteArray, uniffi.ata_ffi.FfiJenisIzinDelegasi, Boolean, String) -> Unit = { _, _, _, _ -> },
    onSelesaikanReview: (Long, Boolean, String) -> Unit = { _, _, _ -> },
    onNyalakanMargin: (String) -> Unit = {},
    onBukaMarginBarang: (ByteArray, String, String) -> Unit = { _, _, _ -> },
    onHapusPesanFitur: () -> Unit = {},
    onPilihFilter: (uniffi.ata_ffi.FfiFilterBarangV10) -> Unit = {},
    onHitungExpiredBulan: (Int) -> String = { "" },
    onPilihCsvPratinjau: (String) -> Unit = {},
    onKonfirmasiImporCsv: (String, List<UInt>, String) -> Boolean = { _, _, _ -> false },
    onBatalPratinjauCsv: () -> Unit = {},
) {
    var kueriCari by remember { mutableStateOf("") }
    var tampilSheetTambah by remember { mutableStateOf(false) }
    var tabTambahAwal by remember { mutableStateOf(0) }
    var barangDipilih by remember { mutableStateOf<FfiBarangDenganSatuanView?>(null) }
    var barangStokDipilih by remember { mutableStateOf<FfiBarangDenganSatuanView?>(null) }
    var tampilScanCari by remember { mutableStateOf(false) }
    var tampilKeamanan by remember { mutableStateOf(false) }
    var tampilCsvCadangan by remember { mutableStateOf(false) }
    var tampilKaryawan by remember { mutableStateOf(false) }
    var tampilMargin by remember { mutableStateOf(false) }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.White)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .testTag("layar_barang"),
    ) {
        Column(modifier = Modifier.fillMaxSize()) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
                modifier = Modifier
                    .fillMaxWidth()
                    .height(54.dp)
                    .padding(horizontal = 16.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    LogoAta(ukuranIkon = 26.dp, ukuranTeks = 22.sp)
                    if (modeLatihanAktif) {
                        Spacer(modifier = Modifier.width(8.dp))
                        Text(
                            text = "LATIHAN",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Bold,
                            fontSize = 10.sp,
                            color = AtaAmberText,
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(AtaAmberBg)
                                .border(1.dp, AtaAmberBorder, RoundedCornerShape(999.dp))
                                .padding(horizontal = 8.dp, vertical = 2.dp),
                        )
                    }
                }
                TitikStatusKoneksi(terhubung = viewState.sync.connected)
            }
            HorizontalDivider(thickness = 1.dp, color = AtaBorder)

            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(Color.White)
                    .padding(horizontal = 16.dp, vertical = 12.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Kelola Barang",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Bold,
                            fontSize = 17.sp,
                            color = AtaSlateDark,
                        )
                        Text(
                            text = "Katalog aktif · Harga beli write-only",
                            fontFamily = PlusJakartaSans,
                            fontSize = 11.sp,
                            color = AtaSlateMuted,
                        )
                    }
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = AtaSlateDark,
                        modifier = Modifier
                            .clip(RoundedCornerShape(12.dp))
                            .clickable {
                                onHapusPesan()
                                tabTambahAwal = 0
                                tampilSheetTambah = true
                            }
                            .testTag("btn_tambah_barang"),
                    ) {
                        Text(
                            text = "+ Tambah",
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 12.5.sp,
                            color = Color.White,
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 9.dp),
                        )
                    }
                }

                Spacer(modifier = Modifier.height(10.dp))

                KotakInputSederhana(
                    nilai = kueriCari,
                    placeholder = "Cari barang / SKU...",
                    onNilaiBerubah = {
                        kueriCari = it
                        onCariBarang(it)
                    },
                    modifier = Modifier.testTag("input_cari_barang"),
                )

                Spacer(modifier = Modifier.height(8.dp))

                BarisAksiFiturBarang(
                    fitur = fiturState,
                    onBukaScan = {
                        onHapusPesanFitur()
                        tampilScanCari = true
                    },
                    onBukaImpor = {
                        onHapusPesan()
                        tabTambahAwal = 2
                        tampilSheetTambah = true
                    },
                    onEksporCepat = {
                        onEksporCsv()
                        onHapusPesanFitur()
                        tampilCsvCadangan = true
                    },
                    onBukaKeamanan = {
                        onHapusPesanFitur()
                        tampilKeamanan = true
                    },
                )

                Spacer(modifier = Modifier.height(8.dp))

                BarisFilterBarangV10(
                    filterAktif = fiturState.filterAktif,
                    ringkasan = fiturState.ringkasanFilter,
                    onPilihFilter = onPilihFilter,
                )

                if (!pesanSukses.isNullOrEmpty()) {
                    Spacer(modifier = Modifier.height(8.dp))
                    Text(
                        text = pesanSukses,
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 12.sp,
                        color = AtaEmerald,
                        modifier = Modifier.testTag("pesan_sukses_barang"),
                    )
                }
            }

            BoxWithConstraints(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .background(AtaSurfaceSoft),
            ) {
                val kolom = if (maxWidth > maxHeight && maxWidth >= 560.dp) 2 else 1
                if (daftarBarang.isEmpty()) {
                    Box(
                        contentAlignment = Alignment.Center,
                        modifier = Modifier
                            .fillMaxSize()
                            .padding(24.dp),
                    ) {
                        Surface(
                            shape = RoundedCornerShape(16.dp),
                            color = Color.White,
                            border = BorderStroke(1.dp, AtaBorder),
                        ) {
                            Text(
                                text = "Belum ada barang di katalog.",
                                fontFamily = PlusJakartaSans,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 13.5.sp,
                                color = AtaSlateDark,
                                modifier = Modifier.padding(horizontal = 24.dp, vertical = 20.dp),
                            )
                        }
                    }
                } else {
                    LazyVerticalGrid(
                        columns = GridCells.Fixed(kolom),
                        contentPadding = PaddingValues(16.dp),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        items(daftarBarang, key = { it.sku }) { barang ->
                            KartuBarang(
                                barang = barang,
                                formatRupiah = formatRupiah,
                                onKlik = {
                                    onHapusPesan()
                                    onBukaRiwayatHarga(barang.productId)
                                    barangDipilih = barang
                                },
                                onKlikStok = {
                                    onHapusPesanFitur()
                                    onBukaStok(barang.productId)
                                    barangStokDipilih = barang
                                },
                            )
                        }
                    }
                }
            }

            NavigasiBawahAta(
                layarAktif = FfiScreen.BARANG,
                bolehKelolaBarang = viewState.cashier?.bolehKelolaBarang == true,
                onPilihLayar = onPilihLayar,
            )
            FooterTerenkripsi(
                dataTerenkripsi = dataTerenkripsi,
                modifier = Modifier.padding(bottom = 6.dp),
            )
        }

        if (tampilSheetTambah) {
            SheetTambahBarang(
                daftarSatuan = daftarSatuan,
                daftarKategori = daftarKategori,
                daftarAvatar = daftarAvatar,
                labelSatuanLainnya = labelSatuanLainnya,
                petunjukSesiPin = petunjukSesiPin,
                sesiKelolaBarangAktif = sesiKelolaBarangAktif,
                peringatanNamaSama = peringatanNamaSama,
                pesanError = pesanError,
                pesanSukses = pesanSukses,
                formatDigitRupiah = formatDigitRupiah,
                onTutup = {
                    onHapusPesan()
                    tampilSheetTambah = false
                },
                onBatalKonfirmasi = onHapusPesan,
                onSimpan = { nama, kat, av, hJual, hGrosir, hBeli, sat, bc, sku, pecahan, tambahan, pin, konfirm, tambahLagi ->
                    val ok = onSimpanBarang(
                        nama,
                        kat,
                        av,
                        hJual,
                        hGrosir,
                        hBeli,
                        sat,
                        bc,
                        sku,
                        pecahan,
                        tambahan,
                        pin,
                        konfirm,
                    )
                    if (ok && !tambahLagi) {
                        tampilSheetTambah = false
                    }
                    ok
                },
                tabAwal = tabTambahAwal,
                daftarPaketSembako = fiturState.daftarPaketSembako,
                templateCsvV10 = fiturState.templateCsvV10,
                barisPratinjauCsv = fiturState.barisPratinjauCsv,
                formatRupiah = formatRupiah,
                onHitungExpiredBulan = onHitungExpiredBulan,
                onPilihCsvPratinjau = onPilihCsvPratinjau,
                onKonfirmasiImporCsv = onKonfirmasiImporCsv,
                onBatalPratinjauCsv = onBatalPratinjauCsv,
                onCekBarcodeForm = onKirimScanBarcode,
            )
        }

        if (tampilKeamanan) {
            DialogCadanganKeamanan(
                hakMenu = fiturState.hakMenu,
                onBukaCsvCadangan = {
                    onHapusPesanFitur()
                    tampilCsvCadangan = true
                },
                onBukaKaryawan = {
                    onHapusPesanFitur()
                    onMuatKaryawan()
                    tampilKaryawan = true
                },
                onBukaMargin = {
                    onHapusPesanFitur()
                    tampilMargin = true
                },
                onTutup = { tampilKeamanan = false },
            )
        }

        barangDipilih?.let { barang ->
            SheetUbahBarang(
                barang = barang,
                riwayatHarga = riwayatHargaAktif,
                panjangPinResmi = panjangPinResmi,
                sesiKelolaBarangAktif = sesiKelolaBarangAktif,
                pesanError = pesanError,
                pesanSukses = pesanSukses,
                formatRupiah = formatRupiah,
                onTutup = {
                    onHapusPesan()
                    barangDipilih = null
                },
                onUbahBarang = { nama, sku, kat, av, bc, hJual, hGrosir, alasan, pin ->
                    val ok = onUbahBarang(barang.productId, nama, sku, kat, av, bc, hJual, hGrosir, alasan, pin)
                    if (ok) {
                        barangDipilih = null
                    }
                    ok
                },
                onUbahHargaCepat = { hBaru, gBaru, alasan, pin ->
                    onUbahHargaCepat(barang.productId, hBaru, gBaru, alasan, pin)
                },
                onAturArsip = { arsipkan, alasan, pin ->
                    val ok = onAturArsipBarang(barang.productId, arsipkan, alasan, pin)
                    if (ok) {
                        barangDipilih = null
                    }
                    ok
                },
            )
        }
        DialogFiturBarangHost(
            fitur = fiturState,
            daftarBarang = daftarBarang,
            sesiAktif = sesiKelolaBarangAktif,
            formatRupiah = formatRupiah,
            barangStokDipilih = barangStokDipilih,
            tampilScanCari = tampilScanCari,
            tampilCsvCadangan = tampilCsvCadangan,
            tampilKaryawan = tampilKaryawan,
            tampilMargin = tampilMargin,
            onTutupStok = {
                onHapusPesanFitur()
                barangStokDipilih = null
            },
            onCatatMutasiStok = onCatatMutasiStok,
            onAturStokMinimum = onAturStokMinimum,
            onKirimScanCari = { raw ->
                onKirimScanBarcode(raw) { nama ->
                    kueriCari = nama
                    onCariBarang(nama)
                }
            },
            onTutupScanCari = { tampilScanCari = false },
            onTutupCsvCadangan = { tampilCsvCadangan = false },
            onEksporCsv = onEksporCsv,
            onImporCsv = onImporCsv,
            onTerbitkanKode = onTerbitkanKode,
            onBuatCadangan = onBuatCadangan,
            onPulihkanCadanganBytes = onPulihkanCadanganBytes,
            onTutupDialogKode = onTutupDialogKode,
            onTutupKaryawan = { tampilKaryawan = false },
            onTambahKaryawan = onTambahKaryawan,
            onAturIzin = onAturIzinKaryawan,
            onSelesaikanReview = onSelesaikanReview,
            onTutupMargin = { tampilMargin = false },
            onNyalakanMargin = onNyalakanMargin,
            onBukaMarginBarang = onBukaMarginBarang,
        )
    }
}

@Composable
private fun KartuBarang(
    barang: FfiBarangDenganSatuanView,
    formatRupiah: (Long) -> String,
    onKlik: () -> Unit,
    onKlikStok: () -> Unit,
) {
    val satuanUtama = barang.units.firstOrNull { it.isBase } ?: barang.units.firstOrNull()
    val satuanLain = barang.units.filter { !it.isBase }
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = Color.White,
        border = BorderStroke(1.dp, AtaBorder),
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onKlik),
    ) {
        Column(modifier = Modifier.padding(14.dp)) {
            Row(
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.weight(1f),
                ) {
                    if (barang.avatarSymbol.isNotEmpty()) {
                        Text(
                            text = barang.avatarSymbol,
                            fontSize = 20.sp,
                            modifier = Modifier.padding(end = 8.dp),
                        )
                    }
                    Column {
                        Text(
                            text = barang.name,
                            fontFamily = PlusJakartaSans,
                            fontWeight = FontWeight.Bold,
                            fontSize = 14.sp,
                            color = AtaSlateDark,
                        )
                        val infoMeta = buildString {
                            append(barang.sku)
                            if (barang.category.isNotEmpty()) {
                                append(" · ")
                                append(barang.category)
                            }
                            if (satuanUtama != null) {
                                append(" · ")
                                append(satuanUtama.unitName)
                                if (satuanUtama.allowFraction) {
                                    append(" (timbang)")
                                }
                            }
                        }
                        Text(
                            text = infoMeta,
                            fontFamily = PlusJakartaSans,
                            fontSize = 11.5.sp,
                            color = AtaSlateMuted,
                        )
                    }
                }
                Column(horizontalAlignment = Alignment.End) {
                    Text(
                        text = if (satuanUtama != null) {
                            "Rp ${formatRupiah(satuanUtama.hargaJualTampilRp)}"
                        } else {
                            "-"
                        },
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.Bold,
                        fontSize = 14.sp,
                        color = AtaSlateDark,
                    )
                    satuanUtama?.wholesalePriceRp?.let { grosir ->
                        Text(
                            text = "Grosir Rp ${formatRupiah(grosir)}",
                            fontFamily = PlusJakartaSans,
                            fontSize = 11.sp,
                            color = AtaEmerald,
                        )
                    }
                }
            }
            if (satuanLain.isNotEmpty()) {
                Spacer(modifier = Modifier.height(6.dp))
                satuanLain.forEach { s ->
                    Text(
                        text = "• ${s.unitName} (${s.isiTeks}) · Rp ${formatRupiah(s.hargaJualTampilRp)}" +
                            (s.wholesalePriceRp?.let { " · Grosir Rp ${formatRupiah(it)}" } ?: ""),
                        fontFamily = PlusJakartaSans,
                        fontSize = 11.sp,
                        color = AtaSlateMuted,
                    )
                }
            }
            Spacer(modifier = Modifier.height(8.dp))
            Row(
                horizontalArrangement = Arrangement.End,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Surface(
                    shape = RoundedCornerShape(8.dp),
                    color = AtaSurfaceSoft,
                    border = BorderStroke(1.dp, AtaBorder),
                    modifier = Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(onClick = onKlikStok)
                        .testTag("btn_stok_barang_${barang.sku}"),
                ) {
                    Text(
                        text = "Kelola Stok",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 11.sp,
                        color = AtaSlateDark,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp),
                    )
                }
            }
        }
    }
}
