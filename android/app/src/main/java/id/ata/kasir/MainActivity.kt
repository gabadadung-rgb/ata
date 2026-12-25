package id.ata.kasir

import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.lightColorScheme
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
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModelProvider
import kotlinx.coroutines.launch
import uniffi.ata_ffi.FfiPeran
import uniffi.ata_ffi.FfiScreen
import uniffi.ata_ffi.FfiUserSummary
import uniffi.ata_ffi.FfiViewState
import uniffi.ata_ffi.versiCore

/**
 * Layar utama tugas 2.2: Masuk dan Buka kasir.
 *
 * UI tidak menghitung uang apa pun; seluruh aturan ada di `ata-core`.
 */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT),
        )
        val viewModel = ViewModelProvider(
            this,
            KasirViewModel.factory(applicationContext),
        )[KasirViewModel::class.java]
        val versi = versiCore()

        setContent {
            MaterialTheme(colorScheme = lightColorScheme()) {
                Surface(
                    modifier = Modifier.fillMaxSize(),
                    color = MaterialTheme.colorScheme.background,
                ) {
                    val uiState by viewModel.state.collectAsState()
                    val scope = rememberCoroutineScope()

                    LaunchedEffect(viewModel) {
                        viewModel.inisialisasiJikaPerlu()
                    }

                    Scaffold(
                        modifier = Modifier.fillMaxSize(),
                        containerColor = MaterialTheme.colorScheme.background,
                    ) { innerPadding ->
                        when (val s = uiState) {
                            UiKasirState.Memuat -> LayarMemuat(
                                versiCore = versi,
                                modifier = Modifier.padding(innerPadding),
                            )

                            is UiKasirState.GagalFatal -> LayarErrorAman(
                                pesan = s.pesanAman,
                                modifier = Modifier.padding(innerPadding),
                            )

                            is UiKasirState.Siap -> {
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
                                        modifier = Modifier.padding(innerPadding),
                                    )

                                    FfiScreen.BUKA_KASIR -> LayarBukaKasir(
                                        state = s.viewState,
                                        sibuk = s.sibuk,
                                        pesanError = s.pesanError,
                                        onBukaKasir = { modal ->
                                            scope.launch { viewModel.bukaKasir(modal) }
                                        },
                                        onLogout = {
                                            scope.launch { viewModel.logout() }
                                        },
                                        modifier = Modifier.padding(innerPadding),
                                    )

                                    else -> LayarSesiTerbuka(
                                        state = s.viewState,
                                        sibuk = s.sibuk,
                                        pesanError = s.pesanError,
                                        onLogout = {
                                            scope.launch { viewModel.logout() }
                                        },
                                        modifier = Modifier.padding(innerPadding),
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
        CircularProgressIndicator()
        Spacer(modifier = Modifier.height(16.dp))
        Text(
            text = "Menyiapkan penyimpanan aman...",
            style = MaterialTheme.typography.bodyLarge,
        )
        Text(
            text = "ata-core $versiCore",
            style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(top = 8.dp),
        )
    }
}

@Composable
private fun LayarErrorAman(
    pesan: String,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .padding(24.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(20.dp)) {
                Text(
                    text = "Tidak dapat membuka database",
                    style = MaterialTheme.typography.titleLarge,
                    color = MaterialTheme.colorScheme.error,
                )
                Spacer(modifier = Modifier.height(8.dp))
                Text(
                    text = pesan,
                    style = MaterialTheme.typography.bodyMedium,
                )
                Spacer(modifier = Modifier.height(8.dp))
                Text(
                    text = "Demi keamanan, aplikasi tidak membuat database baru agar data lama tidak tertimpa.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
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
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(
                text = "Ata Kasir",
                style = MaterialTheme.typography.headlineMedium,
            )
            Text(
                text = "Toko: ${state.storeCode.ifBlank { "-" }}  •  Perangkat: ${state.deviceCode.ifBlank { "-" }}",
                style = MaterialTheme.typography.bodyMedium,
            )
            Text(
                text = "Status: ${if (state.sync.online) "Online" else "Offline"}  •  ata-core $versiCore",
                style = MaterialTheme.typography.bodySmall,
            )
        }

        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(
                    text = "Pilih akun",
                    style = MaterialTheme.typography.titleMedium,
                )
                if (state.users.isEmpty()) {
                    Text(
                        text = "Belum ada akun kasir di perangkat ini.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.error,
                    )
                } else {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        state.users.forEachIndexed { index, user ->
                            FilterChip(
                                selected = index == indeksTerpilih,
                                onClick = { if (!sibuk) indeksTerpilih = index },
                                label = {
                                    Text(
                                        text = if (user.isLocked) {
                                            "${user.name} (Terkunci)"
                                        } else {
                                            user.name
                                        },
                                    )
                                },
                                enabled = !sibuk,
                            )
                        }
                    }
                    userTerpilih?.let { u ->
                        Text(
                            text = "Peran: ${labelPeran(u.role)}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }

                OutlinedTextField(
                    value = pin,
                    onValueChange = { input ->
                        if (input.all { it.isDigit() } && input.length <= 12) {
                            pin = input
                        }
                    },
                    label = { Text("PIN") },
                    singleLine = true,
                    enabled = !sibuk && userTerpilih != null,
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                    modifier = Modifier.fillMaxWidth(),
                )

                if (pesanError != null) {
                    Text(
                        text = pesanError,
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }

                Button(
                    onClick = {
                        userTerpilih?.let { onLogin(it.userId, pin) }
                    },
                    enabled = !sibuk && userTerpilih != null && pin.isNotEmpty(),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    if (sibuk) {
                        CircularProgressIndicator(
                            modifier = Modifier.height(18.dp),
                            strokeWidth = 2.dp,
                        )
                    } else {
                        Text("Masuk")
                    }
                }
            }
        }
    }
}

@Composable
private fun LayarBukaKasir(
    state: FfiViewState,
    sibuk: Boolean,
    pesanError: String?,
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
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text(
            text = "Buka kasir",
            style = MaterialTheme.typography.headlineMedium,
        )
        Text(
            text = "Kasir: ${kasir?.name ?: "-"} (${kasir?.role?.let(::labelPeran) ?: "-"})",
            style = MaterialTheme.typography.bodyMedium,
        )
        Text(
            text = "Toko: ${state.storeCode.ifBlank { "-" }}  •  Perangkat: ${state.deviceCode.ifBlank { "-" }}",
            style = MaterialTheme.typography.bodySmall,
        )

        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                OutlinedTextField(
                    value = teksModal,
                    onValueChange = { input ->
                        if (input.all { it.isDigit() }) {
                            teksModal = input
                        }
                    },
                    label = { Text("Modal awal (Rp, bilangan bulat)") },
                    singleLine = true,
                    enabled = !sibuk,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.fillMaxWidth(),
                )

                if (pesanError != null) {
                    Text(
                        text = pesanError,
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }

                Button(
                    onClick = { onBukaKasir(teksModal) },
                    enabled = !sibuk && teksModal.isNotEmpty(),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    if (sibuk) {
                        CircularProgressIndicator(
                            modifier = Modifier.height(18.dp),
                            strokeWidth = 2.dp,
                        )
                    } else {
                        Text("Buka kasir")
                    }
                }

                OutlinedButton(
                    onClick = onLogout,
                    enabled = !sibuk,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("Keluar")
                }
            }
        }
    }
}

@Composable
private fun LayarSesiTerbuka(
    state: FfiViewState,
    sibuk: Boolean,
    pesanError: String?,
    onLogout: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val kasir = state.cashier
    val sesi = state.session

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text(
            text = "Sesi kasir terbuka",
            style = MaterialTheme.typography.headlineMedium,
        )

        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = "Kasir aktif: ${kasir?.name ?: "-"} (${kasir?.role?.let(::labelPeran) ?: "-"})",
                    style = MaterialTheme.typography.bodyLarge,
                )
                Text(
                    text = "Toko: ${state.storeCode.ifBlank { "-" }}  •  Perangkat: ${state.deviceCode.ifBlank { "-" }}",
                    style = MaterialTheme.typography.bodyMedium,
                )
                Text(
                    text = "Tanggal bisnis: ${formatTanggalBisnis(sesi?.businessDate)}",
                    style = MaterialTheme.typography.bodyMedium,
                )
                Text(
                    text = "Modal awal: Rp${sesi?.openingCash ?: 0L}",
                    style = MaterialTheme.typography.bodyLarge,
                )
                Text(
                    text = "Perintah belum terkirim: ${state.sync.unsentCount}",
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    text = "Layar Jual dilanjutkan pada tugas 2.3.",
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(top = 8.dp),
                )

                if (pesanError != null) {
                    Text(
                        text = pesanError,
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }

                Spacer(modifier = Modifier.height(8.dp))
                OutlinedButton(
                    onClick = onLogout,
                    enabled = !sibuk,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("Keluar (Logout)")
                }
            }
        }
    }
}

private fun labelPeran(peran: FfiPeran): String = when (peran) {
    FfiPeran.CASHIER -> "Kasir"
    FfiPeran.SUPERVISOR -> "Supervisor"
    FfiPeran.MANAGER -> "Manajer"
    FfiPeran.OWNER -> "Pemilik"
}

private fun formatTanggalBisnis(nilai: UInt?): String {
    if (nilai == null) return "-"
    val teks = nilai.toString()
    if (teks.length != 8) return teks
    return "${teks.substring(0, 4)}-${teks.substring(4, 6)}-${teks.substring(6, 8)}"
}
