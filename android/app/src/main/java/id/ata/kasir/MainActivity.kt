package id.ata.kasir

import android.content.pm.ApplicationInfo
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModelProvider
import kotlinx.coroutines.launch
import uniffi.ata_ffi.FfiPeran
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiUiErrorCode
import uniffi.ata_ffi.FfiUserSummary
import uniffi.ata_ffi.FfiViewState
import uniffi.ata_ffi.versiCore

/**
 * Layar utama tugas 2.2: Masuk dan Buka kasir.
 *
 * UI tidak menghitung uang apa pun; seluruh aturan ada di `ata-core`.
 */
class MainActivity : ComponentActivity() {
    private lateinit var viewModel: KasirViewModel

    override fun onStart() {
        super.onStart()
        if (::viewModel.isInitialized) {
            viewModel.saatAplikasiDibuka()
        }
    }

    override fun onStop() {
        if (::viewModel.isInitialized) {
            viewModel.saatAplikasiDiLatar()
        }
        super.onStop()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            window.isNavigationBarContrastEnforced = false
        }
        viewModel = ViewModelProvider(
            this,
            KasirViewModel.factory(applicationContext),
        )[KasirViewModel::class.java]
        val versi = versiCore()

        setContent {
            val temaAktif by viewModel.temaAktif.collectAsState()
            var bukaPilihTema by remember { mutableStateOf(false) }
            val adalahDebug = (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0
            var layarPr4b by remember {
                mutableStateOf(
                    PengaturBarangSatuan.layarUjiDiizinkan(
                        adalahDebug = adalahDebug,
                        namaLayarIntent = intent?.getStringExtra("pr4b_screen"),
                    ),
                )
            }
            var barangPr4b by remember {
                mutableStateOf(
                    BarangLatihan(
                        nama = "Gula Pasir",
                        kode = "GULA-01",
                        rakUtama = "Rak A1",
                        rakCadangan = "Gudang B1",
                        barangTitipan = false,
                        pantauKedaluwarsa = true,
                        pengingatHari = 30,
                        satuanList = listOf(
                            SatuanLatihan("Kg", 1L, 18_000L, adalahDasar = true, bolehPecahan = true),
                            SatuanLatihan("Karung 25kg", 25L, 440_000L, adalahDasar = false, bolehPecahan = false),
                        ),
                    ),
                )
            }

            var barangTersimpanDb by remember {
                mutableStateOf<uniffi.ata_ffi.FfiBarangDenganSatuanView?>(null)
            }
            var daftarBarangDb by remember {
                mutableStateOf<List<uniffi.ata_ffi.FfiBarangDenganSatuanView>>(emptyList())
            }
            var sedangMuatDaftar by remember { mutableStateOf(false) }
            var sedangSimpanBarang by remember { mutableStateOf(false) }
            var sedangProsesSatuan by remember { mutableStateOf(false) }
            var pesanGagalPr4b by remember { mutableStateOf<String?>(null) }
            var pesanSuksesPr4b by remember { mutableStateOf<String?>(null) }
            var sudahUjiSimpan by remember { mutableStateOf(false) }

            AtaTheme(tema = temaAktif) {
                Surface(
                    modifier = Modifier.fillMaxSize(),
                    color = AtaColors.Background,
                ) {
                    val uiState by viewModel.state.collectAsState()
                    val scope = rememberCoroutineScope()

                    if (bukaPilihTema) {
                        DialogPilihTema(
                            temaAktif = temaAktif,
                            onPilihTema = { tema -> viewModel.pilihTema(tema) },
                            onTutup = { bukaPilihTema = false },
                        )
                    }

                    LaunchedEffect(viewModel) {
                        viewModel.inisialisasiJikaPerlu()
                    }

                    // Mode debug khusus CI emulator: buka Mode Latihan otomatis dan muat/simpan barang nyata.
                    LaunchedEffect(layarPr4b, uiState) {
                        if (adalahDebug && (layarPr4b == "daftar_barang" || layarPr4b == "uji_persistensi_simpan")) {
                            if (uiState is UiKasirState.PilihanAwal) {
                                viewModel.pilihModeContoh()
                            } else if (uiState is UiKasirState.Siap) {
                                if (layarPr4b == "uji_persistensi_simpan" && !sudahUjiSimpan) {
                                    sudahUjiSimpan = true
                                    sedangSimpanBarang = true
                                    val contohPersistensi = BarangLatihan(
                                        nama = "Gula Uji Persistensi",
                                        kode = "GULA-PR4E",
                                        rakUtama = "Rak A1",
                                        rakCadangan = "Gudang B1",
                                        barangTitipan = false,
                                        pantauKedaluwarsa = true,
                                        pengingatHari = 30,
                                        satuanList = listOf(
                                            SatuanLatihan("Kg", 1L, 18_000L, adalahDasar = true, bolehPecahan = true),
                                            SatuanLatihan("Karung 25kg", 25L, 440_000L, adalahDasar = false, bolehPecahan = false),
                                        ),
                                    )
                                    viewModel.simpanBarangBaruKeDb(contohPersistensi) { hasil ->
                                        sedangSimpanBarang = false
                                        hasil.onSuccess { item ->
                                            pesanSuksesPr4b = "Tersimpan di SQLCipher: ${item.name} (${item.units.size} satuan)."
                                        }.onFailure { err ->
                                            pesanGagalPr4b = err.message
                                        }
                                        sedangMuatDaftar = true
                                        viewModel.muatBarangDenganSatuan { list ->
                                            daftarBarangDb = list
                                            sedangMuatDaftar = false
                                        }
                                        layarPr4b = "daftar_barang"
                                    }
                                } else if (layarPr4b == "daftar_barang") {
                                    sedangMuatDaftar = true
                                    viewModel.muatBarangDenganSatuan { list ->
                                        daftarBarangDb = list
                                        sedangMuatDaftar = false
                                    }
                                }
                            }
                        } else if (layarPr4b == "daftar_barang" && uiState is UiKasirState.Siap) {
                            sedangMuatDaftar = true
                            viewModel.muatBarangDenganSatuan { list ->
                                daftarBarangDb = list
                                sedangMuatDaftar = false
                            }
                        }
                    }

                    Scaffold(
                        modifier = Modifier.fillMaxSize(),
                        containerColor = AtaColors.Background,
                    ) { innerPadding ->
                        var tanyaKeluarAplikasi by remember { mutableStateOf(false) }

                        if (tanyaKeluarAplikasi) {
                            androidx.compose.material3.AlertDialog(
                                onDismissRequest = { tanyaKeluarAplikasi = false },
                                containerColor = AtaColors.White,
                                title = {
                                    Text(
                                        text = "Keluar dari Ata Kasir?",
                                        color = AtaColors.Ink,
                                        fontSize = 18.sp,
                                        fontWeight = FontWeight.SemiBold,
                                    )
                                },
                                text = {
                                    Text(
                                        text = "Apakah Anda yakin ingin menutup aplikasi?",
                                        color = AtaColors.Muted,
                                        fontSize = 14.sp,
                                    )
                                },
                                confirmButton = {
                                    Button(
                                        onClick = {
                                            tanyaKeluarAplikasi = false
                                            finish()
                                        },
                                        shape = RoundedCornerShape(10.dp),
                                        colors = ButtonDefaults.buttonColors(containerColor = AtaColors.Charcoal),
                                    ) {
                                        Text("Keluar")
                                    }
                                },
                                dismissButton = {
                                    androidx.compose.material3.TextButton(
                                        onClick = { tanyaKeluarAplikasi = false },
                                    ) {
                                        Text("Batal", color = AtaColors.Ink)
                                    }
                                },
                            )
                        }

                        if (adalahDebug && layarPr4b == "layar_awal") {
                            LayarPilihanAwal(
                                versiCore = versi,
                                onPilihModeToko = {
                                    layarPr4b = null
                                    viewModel.pilihModeToko()
                                },
                                onPilihModeContoh = {
                                    layarPr4b = null
                                    viewModel.pilihModeContoh()
                                },
                                modifier = Modifier.padding(innerPadding),
                            )
                        } else if (layarPr4b == "daftar_barang" || (adalahDebug && layarPr4b == "uji_persistensi_simpan")) {
                            BackHandler {
                                pesanGagalPr4b = null
                                pesanSuksesPr4b = null
                                layarPr4b = null
                            }
                            Surface(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .padding(innerPadding),
                                color = AtaColors.Background,
                            ) {
                                LayarDaftarBarang(
                                    daftar = daftarBarangDb,
                                    sedangMemuat = sedangMuatDaftar || sedangSimpanBarang,
                                    pesanStatus = pesanSuksesPr4b,
                                    onTambahBarang = {
                                        pesanGagalPr4b = null
                                        pesanSuksesPr4b = null
                                        layarPr4b = "tambah_barang"
                                    },
                                    onJualBarang = { dbItem ->
                                        barangTersimpanDb = dbItem
                                        barangPr4b = dbItem.keBarangLatihan()
                                        pesanGagalPr4b = null
                                        pesanSuksesPr4b = null
                                        layarPr4b = "jual_satuan"
                                    },
                                    onKembali = {
                                        pesanGagalPr4b = null
                                        pesanSuksesPr4b = null
                                        layarPr4b = null
                                    },
                                )
                            }
                        } else if (layarPr4b == "tambah_barang") {
                            Surface(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .padding(innerPadding),
                                color = AtaColors.Background,
                            ) {
                                LayarTambahBarang(
                                    sedangSimpan = sedangSimpanBarang,
                                    pesanGagal = pesanGagalPr4b,
                                    pesanSukses = pesanSuksesPr4b,
                                    onValidasiSatuanTambahan = { namaSat, teksIsi, teksHarga, bolehPecahan ->
                                        runCatching {
                                            val valid = uniffi.ata_ffi.validasiSatuanTambahanFfi(
                                                nama = namaSat,
                                                teksIsi = teksIsi,
                                                teksHarga = teksHarga,
                                                bolehPecahan = bolehPecahan,
                                            )
                                            SatuanLatihan(
                                                nama = valid.nama,
                                                isiDasar = valid.isiDasar,
                                                hargaJualRp = valid.hargaJualRp,
                                                adalahDasar = false,
                                                bolehPecahan = valid.bolehPecahan,
                                            )
                                        }
                                    },
                                    onValidasiFormBarang = { nama, kode, rakUtama, rakCadangan, titipan, pantauExp, teksPengingatHari, namaDasar, teksHargaDasar, bolehPecahanDasar, satuanTambahan ->
                                        runCatching {
                                            val valid = uniffi.ata_ffi.validasiFormBarangFfi(
                                                uniffi.ata_ffi.FfiInputFormBarang(
                                                    nama = nama,
                                                    kode = kode,
                                                    rakUtama = rakUtama,
                                                    rakCadangan = rakCadangan,
                                                    barangTitipan = titipan,
                                                    pantauKedaluwarsa = pantauExp,
                                                    teksPengingatHari = teksPengingatHari,
                                                    namaDasar = namaDasar,
                                                    teksHargaDasar = teksHargaDasar,
                                                    bolehPecahanDasar = bolehPecahanDasar,
                                                    satuanTambahan = satuanTambahan.map { s ->
                                                        uniffi.ata_ffi.FfiSatuanTambahanFormInput(
                                                            nama = s.nama,
                                                            isiDasar = s.isiDasar,
                                                            hargaJualRp = s.hargaJualRp,
                                                            bolehPecahan = s.bolehPecahan,
                                                        )
                                                    },
                                                ),
                                            )
                                            BarangLatihan(
                                                nama = valid.nama,
                                                kode = valid.kode,
                                                rakUtama = valid.rakUtama,
                                                rakCadangan = valid.rakCadangan,
                                                barangTitipan = valid.barangTitipan,
                                                pantauKedaluwarsa = valid.pantauKedaluwarsa,
                                                pengingatHari = valid.pengingatHari,
                                                satuanList = buildList {
                                                    add(
                                                        SatuanLatihan(
                                                            nama = valid.namaDasar,
                                                            isiDasar = 1L,
                                                            hargaJualRp = valid.hargaDasarRp,
                                                            adalahDasar = true,
                                                            bolehPecahan = valid.bolehPecahanDasar,
                                                        ),
                                                    )
                                                    addAll(
                                                        valid.satuanTambahan.map { s ->
                                                            SatuanLatihan(
                                                                nama = s.nama,
                                                                isiDasar = s.isiDasar,
                                                                hargaJualRp = s.hargaJualRp,
                                                                adalahDasar = false,
                                                                bolehPecahan = s.bolehPecahan,
                                                            )
                                                        },
                                                    )
                                                },
                                            )
                                        }
                                    },
                                    onKembali = {
                                        pesanGagalPr4b = null
                                        pesanSuksesPr4b = null
                                        layarPr4b = "daftar_barang"
                                    },
                                    onLanjutJual = { baru ->
                                        sedangSimpanBarang = true
                                        pesanGagalPr4b = null
                                        pesanSuksesPr4b = null
                                        viewModel.simpanBarangBaruKeDb(baru) { hasil ->
                                            sedangSimpanBarang = false
                                            hasil.onSuccess { dbItem ->
                                                barangPr4b = baru
                                                barangTersimpanDb = dbItem
                                                pesanSuksesPr4b = "Tersimpan di database HP: ${dbItem.name} (${dbItem.units.size} satuan)."
                                                layarPr4b = "jual_satuan"
                                            }.onFailure { err ->
                                                pesanGagalPr4b = err.message
                                            }
                                        }
                                    },
                                )
                            }
                        } else if (layarPr4b == "jual_satuan" || (adalahDebug && layarPr4b == "pesan_gagal")) {
                            BackHandler {
                                pesanGagalPr4b = null
                                pesanSuksesPr4b = null
                                layarPr4b = "daftar_barang"
                            }
                            val pesanErrorTampil = if (layarPr4b == "pesan_gagal" && adalahDebug) {
                                PengaturBarangSatuan.terjemahkanErrorSatuan(
                                    FfiUiErrorCode.UNIT_CONVERSION_CHANGED,
                                )
                            } else {
                                pesanGagalPr4b
                            }
                            Surface(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .padding(innerPadding),
                                color = AtaColors.Background,
                            ) {
                                LayarJualSatuan(
                                    barang = barangPr4b,
                                    pesanGagal = pesanErrorTampil,
                                    pesanSukses = pesanSuksesPr4b,
                                    sedangProses = sedangProsesSatuan,
                                    onHitungPratinjau = { idxSatuan, mode, teksInput ->
                                        val dbItem = barangTersimpanDb
                                        val dbUnit = dbItem?.units?.getOrNull(idxSatuan)
                                        if (dbItem == null || dbUnit == null) {
                                            null
                                        } else {
                                            viewModel.pratinjauJualSatuan(
                                                productId = dbItem.productId,
                                                unitId = dbUnit.unitId,
                                                mode = mode,
                                                teksInput = teksInput,
                                            )
                                        }
                                    },
                                    onKembali = {
                                        pesanGagalPr4b = null
                                        pesanSuksesPr4b = null
                                        layarPr4b = "daftar_barang"
                                    },
                                    onTambahKeKeranjang = { satuan, _, qtyMilli, nominalRp ->
                                        val dbItem = barangTersimpanDb
                                        val dbUnit = dbItem?.units?.firstOrNull { it.unitName == satuan.nama }
                                        if (dbItem == null || dbUnit == null) {
                                            pesanGagalPr4b = "Simpan barang terlebih dahulu agar terhubung ke database HP."
                                        } else {
                                            sedangProsesSatuan = true
                                            pesanGagalPr4b = null
                                            pesanSuksesPr4b = null
                                            viewModel.tambahBarisJualSatuanKeDb(
                                                productId = dbItem.productId,
                                                unitId = dbUnit.unitId,
                                                qtyMilli = qtyMilli,
                                                nominalRp = nominalRp,
                                            ) { hasil ->
                                                sedangProsesSatuan = false
                                                hasil.onSuccess { res ->
                                                    pesanSuksesPr4b = "Masuk keranjang: ${res.unitName}, harga Rp ${formatAngkaId(res.unitPrice)}, jumlah ${formatAngkaId(res.qtyMilli)} milli, total Rp ${formatAngkaId(res.lineTotal)}."
                                                }.onFailure { err ->
                                                    pesanGagalPr4b = err.message
                                                }
                                            }
                                        }
                                    },
                                )
                            }
                        } else if (adalahDebug && layarPr4b == "uji_keranjang_hapus") {
                            var barisContoh by remember {
                                mutableStateOf(
                                    listOf(
                                        uniffi.ata_ffi.FfiCartLineView(
                                            lineNo = 1L,
                                            productId = ByteArray(16),
                                            name = "Gula Pasir (Kg)",
                                            qtyMilli = 5_000L,
                                            unitPrice = 18_000L,
                                            discount = 0L,
                                            grossAmount = 90_000L,
                                            lineTotal = 90_000L,
                                        ),
                                        uniffi.ata_ffi.FfiCartLineView(
                                            lineNo = 2L,
                                            productId = ByteArray(16),
                                            name = "Gula Pasir (Karung 25kg)",
                                            qtyMilli = 2_000L,
                                            unitPrice = 440_000L,
                                            discount = 0L,
                                            grossAmount = 880_000L,
                                            lineTotal = 880_000L,
                                        ),
                                    ),
                                )
                            }
                            Surface(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .padding(innerPadding),
                                color = AtaColors.Background,
                            ) {
                                Column(
                                    modifier = Modifier
                                        .fillMaxSize()
                                        .padding(16.dp),
                                    verticalArrangement = Arrangement.spacedBy(12.dp),
                                ) {
                                    Text(
                                        text = "Keranjang Aktif (Pratinjau Debug)",
                                        color = AtaColors.Ink,
                                        fontSize = 20.sp,
                                        fontWeight = FontWeight.Bold,
                                    )
                                    Text(
                                        text = "Setiap baris memiliki tombol Hapus langsung tanpa harus menekan tanda minus berulang kali. Pratinjau ini hanya aktif di build debug.",
                                        color = AtaColors.Muted,
                                        fontSize = 13.sp,
                                    )
                                    Column(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .clip(RoundedCornerShape(14.dp))
                                            .background(AtaColors.White)
                                            .border(1.dp, AtaColors.Border, RoundedCornerShape(14.dp))
                                            .padding(14.dp),
                                        verticalArrangement = Arrangement.spacedBy(12.dp),
                                    ) {
                                        barisContoh.forEachIndexed { index, line ->
                                            if (index > 0) {
                                                HorizontalDivider(color = AtaColors.Border)
                                            }
                                            BarisKeranjang(
                                                line = line,
                                                revision = 1L,
                                                sibuk = false,
                                                onLangkahJumlah = { _, _, _ -> },
                                                onHapusBaris = { lineNo, _ ->
                                                    barisContoh = barisContoh.filterNot { it.lineNo == lineNo }
                                                },
                                            )
                                        }
                                        if (barisContoh.isEmpty()) {
                                            Text(
                                                text = "Keranjang kosong.",
                                                color = AtaColors.Muted,
                                                fontSize = 13.sp,
                                            )
                                        }
                                    }
                                }
                            }
                        } else if (adalahDebug && layarPr4b == "uji_tombol_cepat") {
                            Surface(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .padding(innerPadding),
                                color = AtaColors.Background,
                            ) {
                                Column(
                                    modifier = Modifier
                                        .fillMaxSize()
                                        .padding(16.dp),
                                    verticalArrangement = Arrangement.spacedBy(12.dp),
                                ) {
                                    Text(
                                        text = "Tombol Cepat Barang (Pratinjau Debug)",
                                        color = AtaColors.Ink,
                                        fontSize = 20.sp,
                                        fontWeight = FontWeight.Bold,
                                    )
                                    Text(
                                        text = "Nama dan ukuran barang (seperti Air Mineral 600ml) tampil utuh dan bisa digeser ke samping di layar sempit. Pratinjau ini hanya aktif di build debug.",
                                        color = AtaColors.Muted,
                                        fontSize = 13.sp,
                                    )
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .background(AtaColors.SurfaceSubtle, RoundedCornerShape(12.dp))
                                            .padding(10.dp),
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        ChipBarangCepat(
                                            namaBarang = "Air Mineral 600ml (Contoh)",
                                            hargaRp = 4_000L,
                                            aktif = true,
                                            onKlik = {},
                                        )
                                    }
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .background(AtaColors.SurfaceSubtle, RoundedCornerShape(12.dp))
                                            .padding(10.dp),
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        ChipBarangCepat(
                                            namaBarang = "Beras Premium 1kg (Contoh)",
                                            hargaRp = 15_000L,
                                            aktif = true,
                                            onKlik = {},
                                        )
                                    }
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .background(AtaColors.SurfaceSubtle, RoundedCornerShape(12.dp))
                                            .padding(10.dp),
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        ChipBarangCepat(
                                            namaBarang = "Gula Pasir 1kg (Contoh)",
                                            hargaRp = 18_000L,
                                            aktif = true,
                                            onKlik = {},
                                        )
                                    }
                                }
                            }
                        } else when (val s = uiState) {
                            UiKasirState.Memuat -> LayarMemuat(
                                versiCore = versi,
                                modifier = Modifier.padding(innerPadding),
                            )

                            UiKasirState.PilihanAwal -> {
                                BackHandler { tanyaKeluarAplikasi = true }
                                LayarPilihanAwal(
                                    versiCore = versi,
                                    onPilihModeToko = { viewModel.pilihModeToko() },
                                    onPilihModeContoh = { viewModel.pilihModeContoh() },
                                    modifier = Modifier.padding(innerPadding),
                                )
                            }

                            is UiKasirState.DaftarPerangkat -> {
                                BackHandler(enabled = !s.sedangMendaftar) {
                                    if (s.bolehKembaliKePilihanAwal) {
                                        viewModel.kembaliKePilihanAwal()
                                    } else {
                                        moveTaskToBack(true)
                                    }
                                }
                                LayarDaftarPerangkat(
                                    state = s,
                                    versiCore = versi,
                                    onUbahTeksManual = { viewModel.perbaruiTeksManualQr(it) },
                                    onProsesTeksQr = { viewModel.prosesTeksQr(it) },
                                    onKonfirmasiDaftar = { viewModel.konfirmasiDaftar() },
                                    onBatalKonfirmasi = { viewModel.batalKonfirmasiDaftar() },
                                    onKembaliPilihanAwal = { viewModel.kembaliKePilihanAwal() },
                                    modifier = Modifier.padding(innerPadding),
                                )
                            }

                            is UiKasirState.PulihkanMintaKodeBaru -> {
                                BackHandler {
                                    if (s.bolehKembaliKePilihanAwal) {
                                        viewModel.kembaliKePilihanAwal()
                                    } else {
                                        moveTaskToBack(true)
                                    }
                                }
                                LayarPulihkanMintaKodeBaru(
                                    state = s,
                                    versiCore = versi,
                                    onBukaDaftarBaru = { viewModel.bukaDaftarDenganKodeBaru() },
                                    onKembaliPilihanAwal = { viewModel.kembaliKePilihanAwal() },
                                    modifier = Modifier.padding(innerPadding),
                                )
                            }

                            is UiKasirState.ErrorStatusAtauUrlHilang -> {
                                BackHandler(enabled = !s.sedangMemproses) {
                                    if (s.bolehKembaliKePilihanAwal) {
                                        viewModel.kembaliKePilihanAwal()
                                    } else {
                                        moveTaskToBack(true)
                                    }
                                }
                                LayarPemulihanStatusToko(
                                    state = s,
                                    versiCore = versi,
                                    onCobaLagi = { viewModel.cobaEvaluasiUlang() },
                                    onUbahInputUrl = { viewModel.perbaruiInputUrlPulih(it) },
                                    onAjukanKonfirmasiUrl = { viewModel.ajukanKonfirmasiUrlPulih() },
                                    onKonfirmasiPulihkanUrl = { viewModel.konfirmasiPulihkanUrlServer() },
                                    onBatalKonfirmasiUrl = { viewModel.batalKonfirmasiUrlPulih() },
                                    onResetStatusBelumTerdaftar = { viewModel.resetStatusRusak() },
                                    onKembaliPilihanAwal = { viewModel.kembaliKePilihanAwal() },
                                    modifier = Modifier.padding(innerPadding),
                                )
                            }

                            is UiKasirState.MenyiapkanDataToko -> {
                                BackHandler { moveTaskToBack(true) }
                                LayarMenyiapkanDataToko(
                                    state = s,
                                    versiCore = versi,
                                    modifier = Modifier.padding(innerPadding),
                                )
                            }

                            is UiKasirState.GagalFatal -> LayarErrorAman(
                                pesan = s.pesanAman,
                                versiCore = versi,
                                modifier = Modifier.padding(innerPadding),
                            )

                            is UiKasirState.Siap -> {
                                // Sambungkan tombol Kembali bawaan Android agar terasa menyatu dengan HP:
                                // - Di sub-layar (Bayar, Tutup Kasir, Status Sinkron): kembali ke layar Jual.
                                // - Di layar utama (Masuk, Buka Kasir, Jual): minimalkan tanpa mematikan sesi aktif.
                                BackHandler(enabled = !s.sibuk) {
                                    when (s.viewState.screen) {
                                        FfiScreen.BAYAR,
                                        FfiScreen.TUTUP_KASIR,
                                        FfiScreen.STATUS_SINKRON,
                                        -> scope.launch { viewModel.kembaliKeJual() }

                                        FfiScreen.MASUK,
                                        FfiScreen.BUKA_KASIR,
                                        FfiScreen.JUAL,
                                        -> {
                                            if (
                                                PengaturStateLayarKasir.tombolKembaliHpKePilihanAwal(
                                                    screen = s.viewState.screen,
                                                    bolehKembaliKePilihanAwal = s.bolehKembaliKePilihanAwal,
                                                )
                                            ) {
                                                viewModel.kembaliKePilihanAwal()
                                            } else {
                                                moveTaskToBack(true)
                                            }
                                        }
                                    }
                                }
                                Column(
                                    modifier = Modifier
                                        .fillMaxSize()
                                        .padding(innerPadding),
                                ) {
                                if (s.bolehKembaliKePilihanAwal) {
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .background(AtaColors.SurfaceSubtle)
                                            .padding(horizontal = 12.dp, vertical = 4.dp),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(
                                            text = "Mode Latihan",
                                            color = AtaColors.Muted,
                                            fontSize = 11.sp,
                                            fontWeight = FontWeight.Medium,
                                        )
                                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                            OutlinedButton(
                                                onClick = { layarPr4b = "daftar_barang" },
                                                enabled = !s.sibuk,
                                                shape = RoundedCornerShape(8.dp),
                                                border = BorderStroke(1.dp, AtaColors.Accent),
                                                contentPadding = androidx.compose.foundation.layout.PaddingValues(
                                                    horizontal = 10.dp,
                                                    vertical = 0.dp,
                                                ),
                                                modifier = Modifier.height(28.dp),
                                            ) {
                                                Text(
                                                    text = "Daftar Barang",
                                                    color = AtaColors.Accent,
                                                    fontSize = 11.sp,
                                                    fontWeight = FontWeight.Medium,
                                                )
                                            }
                                            OutlinedButton(
                                                onClick = { viewModel.kembaliKePilihanAwal() },
                                                enabled = !s.sibuk,
                                                shape = RoundedCornerShape(8.dp),
                                                border = BorderStroke(1.dp, AtaColors.BorderStrong),
                                                contentPadding = androidx.compose.foundation.layout.PaddingValues(
                                                    horizontal = 10.dp,
                                                    vertical = 0.dp,
                                                ),
                                                modifier = Modifier.height(28.dp),
                                            ) {
                                                Text(
                                                    text = "Pilihan Awal",
                                                    color = AtaColors.Ink,
                                                    fontSize = 11.sp,
                                                    fontWeight = FontWeight.Medium,
                                                )
                                            }
                                        }
                                    }
                                }
                                if (s.sinkronBerhenti) {
                                    BannerSinkronBerhenti(
                                        onCobaLagi = { viewModel.cobaEvaluasiUlang() },
                                    )
                                }
                                when (s.viewState.screen) {
                                    FfiScreen.MASUK -> LayarMasuk(
                                        state = s.viewState,
                                        sibuk = s.sibuk,
                                        pesanError = s.pesanError,
                                        tokenBersihkanPin = s.tokenBersihkanPin,
                                        versiCore = versi,
                                        onLogin = { userId, pin ->
                                            scope.launch { viewModel.login(userId, pin) }
                                        },
                                        modifier = Modifier.weight(1f),
                                    )

                                    FfiScreen.BUKA_KASIR -> {
                                        val lastClose = s.viewState.lastClose
                                        val sessionKey = lastClose?.sessionId?.contentHashCode()
                                        var sesiDitutupDilewati by remember(sessionKey) {
                                            mutableStateOf(false)
                                        }
                                        if (lastClose != null && !sesiDitutupDilewati) {
                                            LayarHasilTutupKasir(
                                                state = s.viewState,
                                                lastClose = lastClose,
                                                sibuk = s.sibuk,
                                                pesanError = s.pesanError,
                                                versiCore = versi,
                                                onBukaSesiBaru = { sesiDitutupDilewati = true },
                                                onLogout = {
                                                    scope.launch { viewModel.logout() }
                                                },
                                                onBukaPilihTema = { bukaPilihTema = true },
                                                modifier = Modifier.weight(1f),
                                            )
                                        } else {
                                            LayarBukaKasir(
                                                state = s.viewState,
                                                sibuk = s.sibuk,
                                                pesanError = s.pesanError,
                                                versiCore = versi,
                                                onBukaKasir = { modal ->
                                                    scope.launch { viewModel.bukaKasir(modal) }
                                                },
                                                onLogout = {
                                                    scope.launch { viewModel.logout() }
                                                },
                                                modifier = Modifier.weight(1f),
                                            )
                                        }
                                    }

                                    FfiScreen.JUAL -> LayarJual(
                                        state = s.viewState,
                                        sibuk = s.sibuk,
                                        pesanError = s.pesanError,
                                        versiCore = versi,
                                        onMuatDaftarAwal = {
                                            scope.launch { viewModel.cariProduk("", 0u) }
                                        },
                                        onPindaiBarcode = { kode ->
                                            scope.launch { viewModel.pindaiBarcode(kode) }
                                        },
                                        onPindaiAtauCari = { teks, onSelesai ->
                                            scope.launch {
                                                val berhasilScan = viewModel.pindaiAtauCari(teks)
                                                onSelesai(berhasilScan)
                                            }
                                        },
                                        onCariProduk = { query, page ->
                                            scope.launch { viewModel.cariProduk(query, page) }
                                        },
                                        onTambahProduk = { productId ->
                                            scope.launch { viewModel.tambahProduk(productId) }
                                        },
                                        onLangkahJumlah = { lineNo, revision, tambah ->
                                            scope.launch {
                                                viewModel.langkahJumlahBaris(lineNo, revision, tambah)
                                            }
                                        },
                                        onHapusBaris = { lineNo, revision ->
                                            scope.launch { viewModel.hapusBaris(lineNo, revision) }
                                        },
                                        onTahanKeranjang = { cartId, revision ->
                                            scope.launch { viewModel.tahanKeranjang(cartId, revision) }
                                        },
                                        onLanjutkanKeranjang = { cartId, revision ->
                                            scope.launch { viewModel.lanjutkanKeranjang(cartId, revision) }
                                        },
                                        onBatalkanKeranjang = { cartId, revision ->
                                            scope.launch { viewModel.batalkanKeranjang(cartId, revision) }
                                        },
                                        onBayar = {
                                            scope.launch { viewModel.bukaBayar() }
                                        },
                                        onTutupKasir = {
                                            scope.launch { viewModel.bukaTutupKasir() }
                                        },
                                        onStatusSinkron = {
                                            scope.launch { viewModel.bukaStatusSinkron() }
                                        },
                                        onBukaPilihTema = { bukaPilihTema = true },
                                        onLogout = {
                                            scope.launch { viewModel.logout() }
                                        },
                                        modifier = Modifier.weight(1f),
                                    )

                                    FfiScreen.BAYAR -> LayarBayar(
                                        state = s.viewState,
                                        sibuk = s.sibuk,
                                        pesanError = s.pesanError,
                                        versiCore = versi,
                                        onBayarTunai = { cartId, revision, uang ->
                                            scope.launch { viewModel.bayarTunai(cartId, revision, uang) }
                                        },
                                        onKembaliKeJual = {
                                            scope.launch { viewModel.kembaliKeJual() }
                                        },
                                        onBukaPilihTema = { bukaPilihTema = true },
                                        modifier = Modifier.weight(1f),
                                    )

                                    FfiScreen.TUTUP_KASIR -> LayarTutupKasir(
                                        state = s.viewState,
                                        sibuk = s.sibuk,
                                        pesanError = s.pesanError,
                                        versiCore = versi,
                                        onTutupKasir = { dihitung, disetor ->
                                            scope.launch { viewModel.tutupKasir(dihitung, disetor) }
                                        },
                                        onKembaliKeJual = {
                                            scope.launch { viewModel.kembaliKeJual() }
                                        },
                                        onLogout = {
                                            scope.launch { viewModel.logout() }
                                        },
                                        onBukaPilihTema = { bukaPilihTema = true },
                                        modifier = Modifier.weight(1f),
                                    )

                                    FfiScreen.STATUS_SINKRON -> LayarStatusSinkron(
                                        state = s.viewState,
                                        sibuk = s.sibuk,
                                        versiCore = versi,
                                        onKembali = {
                                            scope.launch { viewModel.kembaliKeJual() }
                                        },
                                        onBukaPilihTema = { bukaPilihTema = true },
                                        modifier = Modifier.weight(1f),
                                    )

                                    else -> LayarSesiTerbuka(
                                        state = s.viewState,
                                        sibuk = s.sibuk,
                                        pesanError = s.pesanError,
                                        versiCore = versi,
                                        onLogout = {
                                            scope.launch { viewModel.logout() }
                                        },
                                        modifier = Modifier.weight(1f),
                                    )
                                }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun HeaderMerek(
    online: Boolean,
    storeCode: String? = null,
    deviceCode: String? = null,
    labelStatusKustom: String? = null,
    statusPositif: Boolean = false,
    modifier: Modifier = Modifier,
) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(34.dp)
                        .clip(RoundedCornerShape(10.dp))
                        .background(AtaColors.Charcoal),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = "A",
                        color = AtaColors.White,
                        fontSize = 18.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = (-0.5).sp,
                    )
                }
                Text(
                    text = "Ata Kasir",
                    color = AtaColors.Ink,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.4).sp,
                )
            }

            if (labelStatusKustom != null) {
                PillStatus(
                    teks = labelStatusKustom,
                    warnaBg = if (statusPositif) AtaColors.SuccessBg else AtaColors.SurfaceSubtle,
                    warnaBorder = if (statusPositif) AtaColors.SuccessBorder else AtaColors.Border,
                    warnaTeks = if (statusPositif) AtaColors.SuccessText else AtaColors.Muted,
                    warnaTitik = if (statusPositif) AtaColors.SuccessText else AtaColors.OfflineDot,
                )
            } else {
                PillStatus(
                    teks = if (online) "Online" else "Offline",
                    warnaBg = AtaColors.SurfaceSubtle,
                    warnaBorder = AtaColors.Border,
                    warnaTeks = AtaColors.Muted,
                    warnaTitik = if (online) AtaColors.SuccessText else AtaColors.OfflineDot,
                )
            }
        }

        if (!storeCode.isNullOrBlank() || !deviceCode.isNullOrBlank()) {
            Text(
                text = "${storeCode.orEmpty().ifBlank { "-" }}  ·  ${deviceCode.orEmpty().ifBlank { "-" }}",
                color = AtaColors.Muted,
                fontSize = 13.sp,
                letterSpacing = 0.2.sp,
            )
        }
    }
}

@Composable
internal fun PillStatus(
    teks: String,
    warnaBg: androidx.compose.ui.graphics.Color,
    warnaBorder: androidx.compose.ui.graphics.Color,
    warnaTeks: androidx.compose.ui.graphics.Color,
    warnaTitik: androidx.compose.ui.graphics.Color? = null,
) {
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(warnaBg)
            .border(BorderStroke(1.dp, warnaBorder), RoundedCornerShape(999.dp))
            .padding(horizontal = 10.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (warnaTitik != null) {
            Box(
                modifier = Modifier
                    .size(6.dp)
                    .clip(CircleShape)
                    .background(warnaTitik),
            )
        }
        Text(
            text = teks,
            color = warnaTeks,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
        )
    }
}

@Composable
internal fun KartuUtama(
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        color = AtaColors.White,
        border = BorderStroke(1.dp, AtaColors.Border),
        shadowElevation = 0.dp,
    ) {
        Column(
            modifier = Modifier.padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            content()
        }
    }
}

@Composable
internal fun BannerError(pesan: String) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(10.dp),
        color = AtaColors.ErrorBg,
        border = BorderStroke(1.dp, AtaColors.ErrorBorder),
    ) {
        Text(
            text = pesan,
            color = AtaColors.ErrorText,
            fontSize = 13.sp,
            lineHeight = 18.sp,
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
        )
    }
}

@Composable
internal fun TombolUtama(
    teks: String,
    sibuk: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    Button(
        onClick = onClick,
        enabled = enabled && !sibuk,
        shape = RoundedCornerShape(12.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = AtaColors.Charcoal,
            contentColor = AtaColors.White,
            disabledContainerColor = AtaColors.DisabledBg,
            disabledContentColor = AtaColors.DisabledText,
        ),
        elevation = ButtonDefaults.buttonElevation(
            defaultElevation = 0.dp,
            pressedElevation = 0.dp,
            disabledElevation = 0.dp,
        ),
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
                text = teks,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                letterSpacing = 0.1.sp,
            )
        }
    }
}

@Composable
internal fun TombolSekunder(
    teks: String,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    OutlinedButton(
        onClick = onClick,
        enabled = enabled,
        shape = RoundedCornerShape(12.dp),
        border = BorderStroke(1.dp, AtaColors.BorderStrong),
        colors = ButtonDefaults.outlinedButtonColors(
            contentColor = AtaColors.Ink,
            disabledContentColor = AtaColors.DisabledText,
        ),
        modifier = Modifier
            .fillMaxWidth()
            .height(48.dp),
    ) {
        Text(
            text = teks,
            fontSize = 14.sp,
            fontWeight = FontWeight.Medium,
        )
    }
}

@Composable
internal fun FooterKeamanan(versiCore: String) {
    Text(
        text = "Data tersimpan aman di HP  ·  Versi aplikasi $versiCore",
        color = AtaColors.SubtleText,
        fontSize = 12.sp,
        letterSpacing = 0.1.sp,
    )
}

@Composable
private fun LayarMemuat(
    versiCore: String,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .padding(24.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        CircularProgressIndicator(
            modifier = Modifier.size(28.dp),
            strokeWidth = 2.5.dp,
            color = AtaColors.Charcoal,
        )
        Spacer(modifier = Modifier.height(16.dp))
        Text(
            text = "Menyiapkan penyimpanan aman...",
            color = AtaColors.Ink,
            fontSize = 15.sp,
            fontWeight = FontWeight.Medium,
        )
        Spacer(modifier = Modifier.height(6.dp))
        FooterKeamanan(versiCore)
    }
}

@Composable
private fun LayarErrorAman(
    pesan: String,
    versiCore: String,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .padding(24.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        KartuUtama {
            Text(
                text = "Tidak dapat membuka data di HP",
                color = AtaColors.ErrorText,
                fontSize = 18.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = pesan,
                color = AtaColors.Ink,
                fontSize = 14.sp,
                lineHeight = 20.sp,
            )
            HorizontalDivider(color = AtaColors.Border)
            Text(
                text = "Demi keamanan, aplikasi tidak membuat data baru agar data lama tidak tertimpa.",
                color = AtaColors.Muted,
                fontSize = 12.sp,
                lineHeight = 18.sp,
            )
        }
        Spacer(modifier = Modifier.height(20.dp))
        FooterKeamanan(versiCore)
    }
}

@Composable
private fun LayarMasuk(
    state: FfiViewState,
    sibuk: Boolean,
    pesanError: String?,
    tokenBersihkanPin: Long,
    versiCore: String,
    onLogin: (ByteArray, String) -> Unit,
    modifier: Modifier = Modifier,
) {
    var indeksTerpilih by remember(state.users.size) { mutableStateOf(0) }
    var pin by remember { mutableStateOf("") }

    // Wajib mengosongkan teks PIN setiap kali percobaan Login selesai (sukses maupun gagal).
    LaunchedEffect(tokenBersihkanPin) {
        pin = ""
    }

    val userTerpilih: FfiUserSummary? = state.users.getOrNull(indeksTerpilih)

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 24.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
            HeaderMerek(
                online = state.sync.online,
                storeCode = state.storeCode,
                deviceCode = state.deviceCode,
            )

            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    text = "Masuk kasir",
                    color = AtaColors.Ink,
                    fontSize = 26.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.6).sp,
                )
                Text(
                    text = "Pilih akun Anda dan masukkan PIN untuk melanjutkan.",
                    color = AtaColors.Muted,
                    fontSize = 14.sp,
                )
            }

            KartuUtama {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        text = "AKUN",
                        color = AtaColors.Muted,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = 0.8.sp,
                    )

                    if (state.users.isEmpty()) {
                        BannerError("Belum ada akun kasir di perangkat ini.")
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            state.users.forEachIndexed { index, user ->
                                BarisAkun(
                                    user = user,
                                    terpilih = index == indeksTerpilih,
                                    enabled = !sibuk,
                                    onClick = { indeksTerpilih = index },
                                )
                            }
                        }
                    }
                }

                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = "PIN",
                        color = AtaColors.Muted,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = 0.8.sp,
                    )
                    OutlinedTextField(
                        value = pin,
                        onValueChange = { input ->
                            if (input.all { it.isDigit() } && input.length <= 12) {
                                pin = input
                            }
                        },
                        placeholder = {
                            Text(
                                text = "Masukkan PIN",
                                color = AtaColors.SubtleText,
                            )
                        },
                        singleLine = true,
                        enabled = !sibuk && userTerpilih != null,
                        visualTransformation = PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                        shape = RoundedCornerShape(12.dp),
                        colors = warnaFieldMatte(),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }

                if (pesanError != null) {
                    BannerError(pesanError)
                }

                TombolUtama(
                    teks = "Masuk",
                    sibuk = sibuk,
                    enabled = userTerpilih != null && pin.isNotEmpty(),
                    onClick = {
                        userTerpilih?.let { onLogin(it.userId, pin) }
                    },
                )
            }
        }

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            FooterKeamanan(versiCore)
        }
    }
}

@Composable
private fun BarisAkun(
    user: FfiUserSummary,
    terpilih: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val warnaBorder = if (terpilih) AtaColors.Charcoal else AtaColors.Border
    val warnaBg = if (terpilih) AtaColors.SurfaceSubtle else AtaColors.White
    val inisial = user.name.trim().firstOrNull()?.uppercaseChar()?.toString() ?: "?"

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(warnaBg)
            .border(BorderStroke(if (terpilih) 1.5.dp else 1.dp, warnaBorder), RoundedCornerShape(12.dp))
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(
            modifier = Modifier
                .size(36.dp)
                .clip(CircleShape)
                .background(if (terpilih) AtaColors.Charcoal else AtaColors.SurfaceSubtle)
                .border(
                    BorderStroke(1.dp, if (terpilih) AtaColors.Charcoal else AtaColors.Border),
                    CircleShape,
                ),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = inisial,
                color = if (terpilih) AtaColors.White else AtaColors.Ink,
                fontSize = 14.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }

        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = user.name,
                color = AtaColors.Ink,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = labelPeran(user.role),
                color = AtaColors.Muted,
                fontSize = 12.sp,
            )
        }

        if (user.isLocked) {
            PillStatus(
                teks = "Terkunci",
                warnaBg = AtaColors.ErrorBg,
                warnaBorder = AtaColors.ErrorBorder,
                warnaTeks = AtaColors.ErrorText,
            )
        } else if (terpilih) {
            Box(
                modifier = Modifier
                    .size(18.dp)
                    .clip(CircleShape)
                    .background(AtaColors.Charcoal),
                contentAlignment = Alignment.Center,
            ) {
                Box(
                    modifier = Modifier
                        .size(6.dp)
                        .clip(CircleShape)
                        .background(AtaColors.White),
                )
            }
        }
    }
}

@Composable
private fun LayarBukaKasir(
    state: FfiViewState,
    sibuk: Boolean,
    pesanError: String?,
    versiCore: String,
    onBukaKasir: (String) -> Unit,
    onLogout: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var teksModal by remember { mutableStateOf("") }
    val kasir = state.cashier

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 24.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
            HeaderMerek(
                online = state.sync.online,
                storeCode = state.storeCode,
                deviceCode = state.deviceCode,
            )

            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    text = "Buka kasir",
                    color = AtaColors.Ink,
                    fontSize = 26.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.6).sp,
                )
                Text(
                    text = "Catat modal awal di laci sebelum memulai transaksi.",
                    color = AtaColors.Muted,
                    fontSize = 14.sp,
                )
            }

            KartuUtama {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(AtaColors.SurfaceSubtle)
                        .padding(horizontal = 14.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column {
                        Text(
                            text = kasir?.name ?: "-",
                            color = AtaColors.Ink,
                            fontSize = 15.sp,
                            fontWeight = FontWeight.Medium,
                        )
                        Text(
                            text = kasir?.role?.let(::labelPeran) ?: "-",
                            color = AtaColors.Muted,
                            fontSize = 12.sp,
                        )
                    }
                    PillStatus(
                        teks = "Aktif",
                        warnaBg = AtaColors.White,
                        warnaBorder = AtaColors.Border,
                        warnaTeks = AtaColors.Ink,
                    )
                }

                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = "MODAL AWAL (RUPIAH)",
                        color = AtaColors.Muted,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = 0.8.sp,
                    )
                    OutlinedTextField(
                        value = teksModal,
                        onValueChange = { input ->
                            if (input.all { it.isDigit() }) {
                                teksModal = input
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
                                text = "Contoh: 250000",
                                color = AtaColors.SubtleText,
                            )
                        },
                        singleLine = true,
                        enabled = !sibuk,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        shape = RoundedCornerShape(12.dp),
                        colors = warnaFieldMatte(),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }

                if (pesanError != null) {
                    BannerError(pesanError)
                }

                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    TombolUtama(
                        teks = "Buka kasir",
                        sibuk = sibuk,
                        enabled = teksModal.isNotEmpty(),
                        onClick = { onBukaKasir(teksModal) },
                    )
                    TombolSekunder(
                        teks = "Keluar",
                        enabled = !sibuk,
                        onClick = onLogout,
                    )
                }
            }
        }

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            FooterKeamanan(versiCore)
        }
    }
}

@Composable
private fun LayarSesiTerbuka(
    state: FfiViewState,
    sibuk: Boolean,
    pesanError: String?,
    versiCore: String,
    onLogout: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val kasir = state.cashier
    val sesi = state.session

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 24.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
            HeaderMerek(
                online = state.sync.online,
                storeCode = state.storeCode,
                deviceCode = state.deviceCode,
                labelStatusKustom = "Sesi Aktif",
                statusPositif = true,
            )

            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    text = "Sesi kasir terbuka",
                    color = AtaColors.Ink,
                    fontSize = 26.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.6).sp,
                )
                Text(
                    text = "Perangkat siap melanjutkan transaksi pada tugas 2.3.",
                    color = AtaColors.Muted,
                    fontSize = 14.sp,
                )
            }

            KartuUtama {
                BarisRingkasan("Kasir aktif", kasir?.name ?: "-")
                HorizontalDivider(color = AtaColors.Border)
                BarisRingkasan("Peran", kasir?.role?.let(::labelPeran) ?: "-")
                HorizontalDivider(color = AtaColors.Border)
                BarisRingkasan("Tanggal bisnis", formatTanggalBisnis(sesi?.businessDate))
                HorizontalDivider(color = AtaColors.Border)
                BarisRingkasan(
                    label = "Modal awal",
                    nilai = "Rp ${formatAngkaRibuan(sesi?.openingCash ?: 0L)}",
                    tebal = true,
                )
                HorizontalDivider(color = AtaColors.Border)
                BarisRingkasan("Belum terkirim", "${state.sync.unsentCount} catatan")

                if (pesanError != null) {
                    BannerError(pesanError)
                }

                Spacer(modifier = Modifier.height(4.dp))
                TombolSekunder(
                    teks = "Keluar (Logout)",
                    enabled = !sibuk,
                    onClick = onLogout,
                )
            }
        }

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            FooterKeamanan(versiCore)
        }
    }
}

@Composable
internal fun BarisRingkasan(
    label: String,
    nilai: String,
    tebal: Boolean = false,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = label,
            color = AtaColors.Muted,
            fontSize = 14.sp,
        )
        Spacer(modifier = Modifier.width(12.dp))
        Text(
            text = nilai,
            color = AtaColors.Ink,
            fontSize = if (tebal) 16.sp else 14.sp,
            fontWeight = if (tebal) FontWeight.SemiBold else FontWeight.Medium,
            style = TextStyle(fontFeatureSettings = "tnum"),
        )
    }
}

@Composable
internal fun warnaFieldMatte() = OutlinedTextFieldDefaults.colors(
    focusedBorderColor = AtaColors.Charcoal,
    unfocusedBorderColor = AtaColors.Border,
    disabledBorderColor = AtaColors.Border,
    focusedContainerColor = AtaColors.White,
    unfocusedContainerColor = AtaColors.SurfaceInput,
    disabledContainerColor = AtaColors.SurfaceSubtle,
    focusedTextColor = AtaColors.Ink,
    unfocusedTextColor = AtaColors.Ink,
    disabledTextColor = AtaColors.Muted,
    cursorColor = AtaColors.Charcoal,
)

internal fun labelPeran(peran: FfiPeran): String = when (peran) {
    FfiPeran.CASHIER -> "Kasir"
    FfiPeran.SUPERVISOR -> "Supervisor"
    FfiPeran.MANAGER -> "Manajer"
    FfiPeran.OWNER -> "Pemilik"
}

internal fun formatTanggalBisnis(nilai: UInt?): String {
    if (nilai == null) return "-"
    val teks = nilai.toString()
    if (teks.length != 8) return teks
    return "${teks.substring(0, 4)}-${teks.substring(4, 6)}-${teks.substring(6, 8)}"
}

/**
 * Hanya pemformatan teks ribuan tanpa perhitungan uang apa pun.
 */
internal fun formatAngkaRibuan(nilai: Long): String {
    val negatif = nilai < 0L
    val teks = if (negatif) nilai.toString().removePrefix("-") else nilai.toString()
    val sb = StringBuilder()
    var hitung = 0
    for (i in teks.length - 1 downTo 0) {
        sb.append(teks[i])
        hitung += 1
        if (hitung == 3 && i != 0) {
            sb.append('.')
            hitung = 0
        }
    }
    if (negatif) sb.append('-')
    return sb.reverse().toString()
}
