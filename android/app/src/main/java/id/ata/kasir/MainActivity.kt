package id.ata.kasir

import android.graphics.Color as AndroidColor
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import id.ata.kasir.ui.barang.LayarBarang
import id.ata.kasir.ui.bukakasir.LayarBukaKasir
import id.ata.kasir.ui.komponen.FooterTerenkripsi
import id.ata.kasir.ui.komponen.LogoAta
import id.ata.kasir.ui.komponen.NavigasiBawahAta
import id.ata.kasir.ui.masuk.LayarMasuk
import id.ata.kasir.ui.theme.AtaBorder
import id.ata.kasir.ui.theme.AtaInk
import id.ata.kasir.ui.theme.AtaSlateDark
import id.ata.kasir.ui.theme.AtaSurfaceSoft
import id.ata.kasir.ui.theme.AtaTheme
import id.ata.kasir.ui.theme.PlusJakartaSans
import kotlinx.coroutines.delay
import uniffi.ata_ffi.FfiScreen

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.light(
                AndroidColor.TRANSPARENT,
                AndroidColor.TRANSPARENT,
            ),
            navigationBarStyle = SystemBarStyle.light(
                AndroidColor.TRANSPARENT,
                AndroidColor.TRANSPARENT,
            ),
        )
        super.onCreate(savedInstanceState)
        setContent {
            val pengelola = remember { PengelolaSesiKasir(applicationContext) }
            val lifecycleOwner = androidx.lifecycle.compose.LocalLifecycleOwner.current
            DisposableEffect(pengelola) {
                pengelola.bukaMode(modeLatihan = false)
                onDispose { pengelola.tutupMesin() }
            }
            DisposableEffect(lifecycleOwner, pengelola) {
                val pengamat = androidx.lifecycle.LifecycleEventObserver { _, event ->
                    if (event == androidx.lifecycle.Lifecycle.Event.ON_STOP) {
                        pengelola.kunciSesiKelolaBarang()
                    }
                }
                lifecycleOwner.lifecycle.addObserver(pengamat)
                onDispose { lifecycleOwner.lifecycle.removeObserver(pengamat) }
            }

            val keadaan by pengelola.keadaan.collectAsState()

            // Baca ulang status dari Rust secara berkala saat di Layar Masuk
            // agar perubahan status kunci ditentukan 100% oleh Rust.
            val fiturState by pengelola.fiturInventory.state.collectAsState()
            LaunchedEffect(keadaan.viewState?.screen, keadaan.sedangModeLatihan) {
                if (keadaan.viewState?.screen == FfiScreen.MASUK) {
                    while (true) {
                        delay(5_000L)
                        pengelola.segarState()
                    }
                } else if (keadaan.viewState?.screen == FfiScreen.BARANG) {
                    pengelola.fiturInventory.segarkanHakMenu()
                }
            }

            AtaTheme {
                val state = keadaan.viewState
                when {
                    keadaan.sedangMemuat && state == null -> {
                        Box(
                            modifier = Modifier
                                .fillMaxSize()
                                .background(Color.White),
                        )
                    }
                    keadaan.sedangDiDaftar && DaftarLokalKonfig.TERSEDIA -> {
                        DaftarLokalKonfig.LayarDaftarAkun(
                            dataTerenkripsi = keadaan.dataTerenkripsi,
                            modeLatihanAktif = keadaan.sedangModeLatihan,
                            terhubung = state?.sync?.connected ?: false,
                            pesanError = keadaan.pesanErrorDaftar,
                            onKembaliMasuk = { pengelola.tutupLayarDaftar() },
                            onHapusError = { pengelola.hapusPesanErrorDaftar() },
                            onKirimDaftar = { toko, nama, email, pin ->
                                pengelola.kirimDaftarLokal(toko, nama, email, pin)
                            },
                        )
                    }
                    state == null || state.screen == FfiScreen.MASUK -> {
                        LayarMasuk(
                            viewState = state,
                            dataTerenkripsi = keadaan.dataTerenkripsi,
                            modeLatihanAktif = keadaan.sedangModeLatihan,
                            pesanErrorLayar = keadaan.pesanErrorLayar,
                            pesanErrorPin = keadaan.pesanErrorPin,
                            kodeErrorFatal = keadaan.kodeErrorFatal,
                            onToggleModeLatihan = {
                                pengelola.bukaMode(modeLatihan = !keadaan.sedangModeLatihan)
                            },
                            onBukaDaftar = { pengelola.bukaLayarDaftar() },
                            onKirimLogin = { userId, pin ->
                                pengelola.kirimLogin(userId, pin)
                            },
                            onHapusErrorPin = { pengelola.hapusPesanErrorPin() },
                            onCobaLagi = { pengelola.bukaMode(modeLatihan = keadaan.sedangModeLatihan) },
                            pesanErrorPemulihan = fiturState.pesanErrorFitur,
                            pesanSuksesPemulihan = fiturState.pesanSuksesFitur,
                            onResetPinPemulihan = { kode, pinBaru ->
                                pengelola.fiturInventory.resetPinPemulihan(kode, pinBaru)
                            },
                            onPulihkanCadanganBytes = { bytes, kode ->
                                pengelola.fiturInventory.pulihkanCadanganBytes(bytes, kode)
                            },
                        )
                    }
                    state.screen == FfiScreen.BARANG -> {
                        LayarBarang(
                            viewState = state,
                            daftarBarang = keadaan.daftarBarang,
                            daftarSatuan = keadaan.daftarSatuanBawaan,
                            daftarKategori = keadaan.daftarKategoriBawaan,
                            daftarAvatar = keadaan.daftarAvatarBawaan,
                            labelSatuanLainnya = keadaan.labelSatuanLainnya,
                            petunjukSesiPin = keadaan.petunjukSesiPin,
                            panjangPinResmi = keadaan.panjangPinResmi,
                            sesiKelolaBarangAktif = keadaan.sesiKelolaBarangAktif,
                            peringatanNamaSama = keadaan.peringatanNamaSama,
                            riwayatHargaAktif = keadaan.riwayatHargaAktif,
                            dataTerenkripsi = keadaan.dataTerenkripsi,
                            modeLatihanAktif = keadaan.sedangModeLatihan,
                            pesanError = keadaan.pesanErrorBarang,
                            pesanSukses = keadaan.pesanSuksesBarang,
                            formatRupiah = { nilai -> pengelola.formatRupiahDariRust(nilai) },
                            formatDigitRupiah = { teks -> pengelola.formatDigitModalDariRust(teks) },
                            onCariBarang = { kueri -> pengelola.cariBarang(kueri) },
                            onSimpanBarang = { nama, kategori, avatar, hargaJual, hargaGrosir, hargaBeli, satuan, barcode, skuOpsional, bolehPecahan, satuanTambahan, pin, konfirmasiNamaSama ->
                                pengelola.simpanBarangBaru(
                                    nama,
                                    kategori,
                                    avatar,
                                    hargaJual,
                                    hargaGrosir,
                                    hargaBeli,
                                    satuan,
                                    barcode,
                                    skuOpsional,
                                    bolehPecahan,
                                    satuanTambahan,
                                    pin,
                                    konfirmasiNamaSama,
                                ).also { ok -> if (ok) pengelola.fiturInventory.segarkanHakMenu() }
                            },
                            onBukaRiwayatHarga = { pid -> pengelola.muatRiwayatHarga(pid) },
                            onUbahBarang = { pid, nama, sku, kat, av, bc, hJual, hGrosir, alasan, pin ->
                                pengelola.ubahBarang(pid, nama, sku, kat, av, bc, hJual, hGrosir, alasan, pin)
                                    .also { ok -> if (ok) pengelola.fiturInventory.segarkanHakMenu() }
                            },
                            onUbahHargaCepat = { pid, hBaru, gBaru, alasan, pin ->
                                pengelola.ubahHargaCepat(pid, hBaru, gBaru, alasan, pin)
                                    .also { ok -> if (ok) pengelola.fiturInventory.segarkanHakMenu() }
                            },
                            onAturArsipBarang = { pid, arsipkan, alasan, pin ->
                                pengelola.aturArsipBarang(pid, arsipkan, alasan, pin)
                                    .also { ok -> if (ok) pengelola.fiturInventory.segarkanHakMenu() }
                            },
                            onHapusPesan = { pengelola.hapusPesanBarang() },
                            onPilihLayar = { tujuan -> pengelola.navigasiKe(tujuan) },
                            fiturState = fiturState,
                            onBukaStok = { pid -> pengelola.fiturInventory.muatStokBarang(pid) },
                            onCatatMutasiStok = { pid, jml, jenis, cat, pin ->
                                pengelola.fiturInventory.catatMutasiStok(pid, jml, jenis, cat, pin)
                            },
                            onAturStokMinimum = { pid, min, pin ->
                                pengelola.fiturInventory.aturStokMinimum(pid, min, pin)
                            },
                            onKirimScanBarcode = { raw, cb ->
                                pengelola.fiturInventory.cariBarcodeMentah(raw, cb)
                            },
                            onEksporCsv = { pengelola.fiturInventory.eksporCsv() },
                            onImporCsv = { isi, pin ->
                                pengelola.fiturInventory.imporCsv(isi, pin)
                                pengelola.cariBarang("")
                            },
                            onTerbitkanKode = { pin -> pengelola.fiturInventory.terbitkanKodePemulihan(pin) },
                            onBuatCadangan = { pin -> pengelola.fiturInventory.buatCadangan(pin) },
                            onPulihkanCadanganBytes = { bytes, kode ->
                                pengelola.fiturInventory.pulihkanCadanganBytes(bytes, kode)
                            },
                            onTutupDialogKode = { pengelola.fiturInventory.tutupDialogKodePemulihan() },
                            onMuatKaryawan = { pengelola.fiturInventory.muatKaryawanDanReview() },
                            onTambahKaryawan = { nama, peran, pinK, pinO ->
                                pengelola.fiturInventory.tambahKaryawan(nama, peran, pinK, pinO)
                                pengelola.segarState()
                            },
                            onAturIzinKaryawan = { uid, jenis, aktif, pinO ->
                                pengelola.fiturInventory.aturIzinKaryawan(uid, jenis, aktif, pinO)
                            },
                            onSelesaikanReview = { id, setujui, pinO ->
                                pengelola.fiturInventory.selesaikanReview(id, setujui, pinO)
                            },
                            onNyalakanMargin = { pinO -> pengelola.fiturInventory.nyalakanKunciMargin(pinO) },
                            onBukaMarginBarang = { pid, sku, pinO ->
                                pengelola.fiturInventory.bukaMarginBarang(pid, sku, pinO)
                            },
                            onHapusPesanFitur = { pengelola.fiturInventory.hapusPesan() },
                            onPilihFilter = { f -> pengelola.fiturInventory.pilihFilter(f) },
                            onHitungExpiredBulan = { bln -> pengelola.fiturInventory.hitungExpiredTambahBulan(bln) },
                            onPilihCsvPratinjau = { isi -> pengelola.fiturInventory.pratinjauCsvV10(isi) },
                            onKonfirmasiImporCsv = { isi, pilih, pin ->
                                val ok = pengelola.fiturInventory.imporCsvV10Atomik(isi, pilih, pin)
                                if (ok) pengelola.cariBarang("")
                                ok
                            },
                            onBatalPratinjauCsv = { pengelola.fiturInventory.batalPratinjauCsv() },
                        )
                    }
                    state.screen == FfiScreen.BUKA_KASIR || !keadaan.modalAwalDibukaTeks.isNullOrEmpty() -> {
                        LayarBukaKasir(
                            viewState = state,
                            dataTerenkripsi = keadaan.dataTerenkripsi,
                            modeLatihanAktif = keadaan.sedangModeLatihan,
                            modalAwalDibukaTeks = keadaan.modalAwalDibukaTeks,
                            pesanError = keadaan.pesanErrorModalAwal,
                            formatRupiah = { nilai -> pengelola.formatRupiahDariRust(nilai) },
                            formatDigitModal = { teks -> pengelola.formatDigitModalDariRust(teks) },
                            onBukaShift = { teks -> pengelola.bukaShift(teks) },
                            onHapusError = { pengelola.hapusPesanErrorModalAwal() },
                            onKeluar = { pengelola.keluar() },
                            onPilihLayar = { tujuan -> pengelola.navigasiKe(tujuan) },
                        )
                    }
                    else -> {
                        LayarShiftSudahTerbuka(
                            dataTerenkripsi = keadaan.dataTerenkripsi,
                            bolehKelolaBarang = state.cashier?.bolehKelolaBarang == true,
                            onPilihLayar = { tujuan -> pengelola.navigasiKe(tujuan) },
                            onKeluar = { pengelola.keluar() },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun LayarShiftSudahTerbuka(
    dataTerenkripsi: Boolean,
    bolehKelolaBarang: Boolean,
    onPilihLayar: (FfiScreen) -> Unit,
    onKeluar: () -> Unit,
) {
    Column(
        verticalArrangement = Arrangement.SpaceBetween,
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = Modifier
            .fillMaxSize()
            .background(Color.White)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .padding(horizontal = 24.dp, vertical = 16.dp),
    ) {
        LogoAta(ukuranIkon = 32.dp, ukuranTeks = 26.sp)
        Surface(
            shape = RoundedCornerShape(16.dp),
            color = AtaSurfaceSoft,
            border = BorderStroke(1.dp, AtaBorder),
            modifier = Modifier
                .fillMaxWidth()
                .testTag("layar_shift_terbuka"),
        ) {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                modifier = Modifier.padding(24.dp),
            ) {
                Text(
                    text = "Shift sudah terbuka.",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Bold,
                    fontSize = 18.sp,
                    color = AtaInk,
                )
                Spacer(modifier = Modifier.height(8.dp))
                Text(
                    text = "Layar penjualan akan hadir pada tahap berikutnya.",
                    fontFamily = PlusJakartaSans,
                    fontWeight = FontWeight.Normal,
                    fontSize = 14.sp,
                    color = AtaInk,
                    textAlign = TextAlign.Center,
                )
                Spacer(modifier = Modifier.height(20.dp))
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = AtaSlateDark,
                    modifier = Modifier
                        .clip(RoundedCornerShape(12.dp))
                        .clickable(onClick = onKeluar)
                        .testTag("btn_keluar_shift_terbuka"),
                ) {
                    Text(
                        text = "Keluar",
                        fontFamily = PlusJakartaSans,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 14.sp,
                        color = Color.White,
                        modifier = Modifier.padding(horizontal = 24.dp, vertical = 10.dp),
                    )
                }
            }
        }
        Column(modifier = Modifier.fillMaxWidth()) {
            NavigasiBawahAta(
                layarAktif = FfiScreen.JUAL,
                bolehKelolaBarang = bolehKelolaBarang,
                onPilihLayar = onPilihLayar,
            )
            FooterTerenkripsi(dataTerenkripsi = dataTerenkripsi)
        }
    }
}
