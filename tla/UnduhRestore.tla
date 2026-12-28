---------------------------- MODULE UnduhRestore ----------------------------
(* Model formal RFC-0017: Penanda restore server (restore_epoch), tanda acak  *)
(* baris log (change_token), dan unduh ulang aman (staging + atomic swap).    *)
(*                                                                            *)
(* Yang dimodelkan:                                                           *)
(* - Satu server dengan log perubahan (change_token unik per baris baru)      *)
(* - Backup dan pemulihan server sampai MaxRestore kali (termasuk 2 kali)     *)
(* - Operator bisa memutar restore_epoch (rotateEpoch = TRUE) atau LUPA       *)
(*   memutar restore_epoch (rotateEpoch = FALSE) saat restore                 *)
(* - Satu HP kasir dengan katalog aktif (terpisah dari tabel staging)         *)
(* - Unduh bertahap ke staging, bisa terputus di tengah lalu dilanjutkan,     *)
(*   atau diulang dari awal bila server dipulihkan lagi di tengah staging     *)
(* - Kasir boleh berjualan saat unduh ulang berlangsung (keputusan 1A)        *)
(*   dan penjualan + antrean kirim lokal tidak pernah hilang/terhapus         *)
(*                                                                            *)
(* Pengecekan change_token dikendalikan oleh CONSTANT CheckToken:             *)
(* - CheckToken = TRUE  -> sesuai RFC-0017 (harus LOLOS semua invarian)       *)
(* - CheckToken = FALSE -> uji negatif (harus MENEMUKAN pelanggaran saat      *)
(*                         operator lupa memutar restore_epoch)               *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS MaxSeq,       \* panjang maksimum log perubahan di server
          MaxRestore,   \* jumlah maksimum pemulihan server (mis. 2)
          MaxSales,     \* jumlah maksimum penjualan lokal kasir
          CheckToken    \* TRUE: cek change_token; FALSE: matikan cek token

VARIABLES
  \* --- Status Server ---
  serverEpoch,    \* epoch yang aktif di server (mulai 1)
  nextEpoch,      \* penghitung untuk menghasilkan ID epoch baru unik
  serverLog,      \* urutan change_token di server (indeks 1..Len(serverLog))
  nextToken,      \* penghitung untuk menghasilkan change_token unik
  backup,         \* snapshot backup terakhir [epoch, log]
  restores,       \* berapa kali server sudah dipulihkan (0..MaxRestore)
  history,        \* himpunan semua prefix log sah yang pernah ada di server

  \* --- Status HP (Katalog Aktif) ---
  initialSyncDone,\* TRUE bila HP sudah pernah selesai unduh awal (1A)
  clientEpoch,    \* server_restore_epoch yang tersimpan di HP
  clientToken,    \* sync_cursor_token (0 jika cursor = 0)
  clientLog,      \* katalog aktif di HP (prefiks log yang sudah diterapkan)

  \* --- Status HP (Staging Unduh Ulang) ---
  resyncing,      \* TRUE bila HP sedang unduh ulang ke tabel staging
  stagingEpoch,   \* resync_target_epoch
  stagingToken,   \* resync_cursor_token (0 jika stagingCursor = 0)
  stagingLog,     \* isi sementara di tabel sync_staging_*
  netUp,          \* status koneksi jaringan saat ini (bisa putus di tengah)

  \* --- Status Penjualan & Antrean Kirim Lokal HP ---
  localSales,     \* jumlah penjualan lokal tersimpan
  outbox,         \* himpunan nomor penjualan lokal di antrean kirim
  salesSnapshot,  \* catatan monoton untuk membuktikan tidak pernah menyusut

  \* --- Catatan Uji Observasi ---
  silentMiss      \* TRUE jika server pernah menjawab "tidak ada perubahan"
                  \* padahal katalog aktif HP berbeda dengan log server

vars == <<serverEpoch, nextEpoch, serverLog, nextToken, backup, restores,
          history, initialSyncDone, clientEpoch, clientToken, clientLog,
          resyncing, stagingEpoch, stagingToken, stagingLog, netUp,
          localSales, outbox, salesSnapshot, silentMiss>>

LastToken(log) == IF Len(log) = 0 THEN 0 ELSE log[Len(log)]

\* Pengecekan server di GET /v1/sync/downlink sesuai RFC-0017 bagian 1 & 5
NeedResync(ep, cur, tok) ==
  \/ ep /= serverEpoch
  \/ cur > Len(serverLog)
  \/ (CheckToken /\ cur > 0 /\ tok /= serverLog[cur])

Init ==
  /\ serverEpoch = 1
  /\ nextEpoch = 2
  /\ serverLog = <<1>>          \* mulai dengan 1 baris data awal di server
  /\ nextToken = 2
  /\ backup = [epoch |-> 1, log |-> <<1>>]
  /\ restores = 0
  /\ history = {<<>>, <<1>>}
  /\ initialSyncDone = FALSE
  /\ clientEpoch = 1
  /\ clientToken = 0
  /\ clientLog = <<>>
  /\ resyncing = FALSE
  /\ stagingEpoch = 0
  /\ stagingToken = 0
  /\ stagingLog = <<>>
  /\ netUp = TRUE
  /\ localSales = 0
  /\ outbox = {}
  /\ salesSnapshot = 0
  /\ silentMiss = FALSE

\* ---------------------------------------------------------------------------
\* Aksi Server: tulis perubahan baru, ambil backup, dan pulihkan dari backup
\* ---------------------------------------------------------------------------

\* Pemilik menambah barang / ubah harga / ubah peran -> change_token unik baru
ServerWrite ==
  /\ Len(serverLog) < MaxSeq
  /\ LET newLog == Append(serverLog, nextToken) IN
     /\ serverLog' = newLog
     /\ nextToken' = nextToken + 1
     /\ history' = history \cup {newLog}
     /\ UNCHANGED <<serverEpoch, nextEpoch, backup, restores,
                    initialSyncDone, clientEpoch, clientToken, clientLog,
                    resyncing, stagingEpoch, stagingToken, stagingLog, netUp,
                    localSales, outbox, salesSnapshot, silentMiss>>

\* Backup server diambil (hanya menyimpan epoch & log saat itu)
TakeBackup ==
  /\ backup' = [epoch |-> serverEpoch, log |-> serverLog]
  /\ UNCHANGED <<serverEpoch, nextEpoch, serverLog, nextToken, restores,
                 history, initialSyncDone, clientEpoch, clientToken, clientLog,
                 resyncing, stagingEpoch, stagingToken, stagingLog, netUp,
                 localSales, outbox, salesSnapshot, silentMiss>>

\* Restore server dari backup:
\* rotateEpoch = TRUE  -> operator mengganti ATA_RESTORE_EPOCH (sesuai panduan)
\* rotateEpoch = FALSE -> operator LUPA mengganti ATA_RESTORE_EPOCH
Restore(rotateEpoch) ==
  /\ restores < MaxRestore
  /\ restores' = restores + 1
  /\ serverLog' = backup.log
  /\ IF rotateEpoch
       THEN /\ serverEpoch' = nextEpoch
            /\ nextEpoch' = nextEpoch + 1
       ELSE /\ serverEpoch' = backup.epoch
            /\ UNCHANGED nextEpoch
  /\ UNCHANGED <<nextToken, backup, history,
                 initialSyncDone, clientEpoch, clientToken, clientLog,
                 resyncing, stagingEpoch, stagingToken, stagingLog, netUp,
                 localSales, outbox, salesSnapshot, silentMiss>>

\* ---------------------------------------------------------------------------
\* Aksi Jaringan: koneksi bisa putus dan pulih kapan saja (terputus di tengah)
\* ---------------------------------------------------------------------------

NetDisconnect ==
  /\ netUp = TRUE
  /\ netUp' = FALSE
  /\ UNCHANGED <<serverEpoch, nextEpoch, serverLog, nextToken, backup, restores,
                 history, initialSyncDone, clientEpoch, clientToken, clientLog,
                 resyncing, stagingEpoch, stagingToken, stagingLog,
                 localSales, outbox, salesSnapshot, silentMiss>>

NetReconnect ==
  /\ netUp = FALSE
  /\ netUp' = TRUE
  /\ UNCHANGED <<serverEpoch, nextEpoch, serverLog, nextToken, backup, restores,
                 history, initialSyncDone, clientEpoch, clientToken, clientLog,
                 resyncing, stagingEpoch, stagingToken, stagingLog,
                 localSales, outbox, salesSnapshot, silentMiss>>

\* ---------------------------------------------------------------------------
\* Aksi HP: Unduh inkremental normal (saat tidak sedang resync)
\* ---------------------------------------------------------------------------

\* HP meminta perubahan sejak clientLog; server menolak 409 RESYNC_REQUIRED
\* bila epoch beda, cursor > last_seq, atau (CheckToken) token tidak cocok.
ClientPullOrDetect ==
  /\ netUp = TRUE
  /\ ~resyncing
  /\ IF NeedResync(clientEpoch, Len(clientLog), clientToken)
       THEN \* Server membalas 409 RESYNC_REQUIRED -> HP mulai staging dari 0
            /\ resyncing' = TRUE
            /\ stagingEpoch' = serverEpoch
            /\ stagingToken' = 0
            /\ stagingLog' = <<>>
            /\ UNCHANGED <<clientEpoch, clientToken, clientLog,
                           initialSyncDone, silentMiss>>
       ELSE IF Len(clientLog) < Len(serverLog)
              THEN \* Unduh satu halaman inkremental berikutnya
                   LET nextCur == Len(clientLog) + 1
                       newLog  == Append(clientLog, serverLog[nextCur])
                   IN
                   /\ clientLog' = newLog
                   /\ clientToken' = LastToken(newLog)
                   /\ initialSyncDone' = TRUE
                   /\ UNCHANGED <<clientEpoch, resyncing, stagingEpoch,
                                  stagingToken, stagingLog, silentMiss>>
              ELSE \* Server menjawab "Tidak ada perubahan" (changes = []).
                   \* Jika ternyata isi katalog HP /= serverLog, ini SILENT MISS!
                   /\ IF clientLog /= serverLog
                        THEN silentMiss' = TRUE
                        ELSE UNCHANGED silentMiss
                   /\ UNCHANGED <<clientEpoch, clientToken, clientLog,
                                  initialSyncDone, resyncing, stagingEpoch,
                                  stagingToken, stagingLog>>
  /\ UNCHANGED <<serverEpoch, nextEpoch, serverLog, nextToken, backup, restores,
                 history, netUp, localSales, outbox, salesSnapshot>>

\* ---------------------------------------------------------------------------
\* Aksi HP: Unduh ulang ke staging (terpisah dari katalog aktif)
\* ---------------------------------------------------------------------------

\* Ambil satu halaman ke staging. Bila server ternyata dipulihkan lagi di
\* tengah staging sehingga epoch/cursor/token tidak cocok, buang staging lama
\* dan mulai ulang bersih dari cursor = 0 untuk epoch terbaru.
StagingStep ==
  /\ netUp = TRUE
  /\ resyncing
  /\ IF NeedResync(stagingEpoch, Len(stagingLog), stagingToken)
       THEN \* Restore terjadi lagi di tengah staging -> ulang dari cursor 0
            /\ stagingEpoch' = serverEpoch
            /\ stagingToken' = 0
            /\ stagingLog' = <<>>
            /\ UNCHANGED <<initialSyncDone, clientEpoch, clientToken, clientLog,
                           resyncing>>
       ELSE IF Len(stagingLog) < Len(serverLog)
              THEN \* Simpan satu baris/halaman berikutnya ke tabel staging
                   LET nextCur == Len(stagingLog) + 1
                       newStg  == Append(stagingLog, serverLog[nextCur])
                   IN
                   /\ stagingLog' = newStg
                   /\ stagingToken' = LastToken(newStg)
                   /\ UNCHANGED <<initialSyncDone, clientEpoch, clientToken,
                                  clientLog, resyncing, stagingEpoch>>
              ELSE \* Halaman terakhir (has_more = false) -> Atomic Swap (BEGIN IMMEDIATE)
                   /\ clientEpoch' = stagingEpoch
                   /\ clientToken' = stagingToken
                   /\ clientLog' = stagingLog
                   /\ initialSyncDone' = TRUE
                   /\ resyncing' = FALSE
                   /\ stagingEpoch' = 0
                   /\ stagingToken' = 0
                   /\ stagingLog' = <<>>
  /\ UNCHANGED <<serverEpoch, nextEpoch, serverLog, nextToken, backup, restores,
                 history, netUp, localSales, outbox, salesSnapshot, silentMiss>>

\* ---------------------------------------------------------------------------
\* Aksi Kasir: Jualan lokal (boleh saat resyncing jika initialSyncDone = TRUE)
\* ---------------------------------------------------------------------------

LocalSale ==
  /\ initialSyncDone = TRUE
  /\ localSales < MaxSales
  /\ localSales' = localSales + 1
  /\ outbox' = outbox \cup {localSales + 1}
  /\ salesSnapshot' = localSales + 1
  /\ UNCHANGED <<serverEpoch, nextEpoch, serverLog, nextToken, backup, restores,
                 history, initialSyncDone, clientEpoch, clientToken, clientLog,
                 resyncing, stagingEpoch, stagingToken, stagingLog, netUp,
                 silentMiss>>

Next ==
  \/ ServerWrite
  \/ TakeBackup
  \/ Restore(TRUE)
  \/ Restore(FALSE)
  \/ NetDisconnect
  \/ NetReconnect
  \/ ClientPullOrDetect
  \/ StagingStep
  \/ LocalSale

Spec == Init /\ [][Next]_vars

----------------------------------------------------------------------------
\* INVARIAN YANG DIBUKTIKAN (RFC-0017 bagian 6)
----------------------------------------------------------------------------

\* 1. Tidak pernah ada perubahan pasca-restore yang terlewat diam-diam:
\*    - Server tidak pernah menjawab "tidak ada perubahan" saat isi berbeda.
\*    - Bila tidak sedang resync, epoch sama, dan token cocok, maka isi
\*      katalog aktif HP wajib sama persis dengan prefiks server saat ini.
NoSilentMiss ==
  /\ silentMiss = FALSE
  /\ ((~resyncing /\ clientEpoch = serverEpoch /\ Len(clientLog) <= Len(serverLog)
       /\ (clientToken = 0 \/ clientToken = serverLog[Len(clientLog)]))
      => clientLog = SubSeq(serverLog, 1, Len(clientLog)))

\* 2. Katalog aktif HP tidak pernah tercampur setengah epoch lama dan setengah
\*    epoch baru: isinya selalu merupakan salah satu snapshot log sah dari server.
AtomicCatalog ==
  clientLog \in history

\* 3. Unduh ulang atau restore tidak pernah menghapus/mengurangi penjualan lokal
\*    maupun antrean kirim di HP.
SalesAndOutboxSafe ==
  /\ localSales = salesSnapshot
  /\ outbox = 1..localSales

\* 4. Ketika operator lupa memutar restore_epoch (epoch masih sama) dan log
\*    server sudah melewati cursor HP, jika token berbeda maka server wajib
\*    meminta resync (tidak boleh meloloskan cek).
TokenCatchesForgotEpoch ==
  (CheckToken /\ ~resyncing /\ clientEpoch = serverEpoch
   /\ Len(clientLog) > 0 /\ Len(clientLog) <= Len(serverLog)
   /\ clientToken /= serverLog[Len(clientLog)])
  => NeedResync(clientEpoch, Len(clientLog), clientToken)

=============================================================================
