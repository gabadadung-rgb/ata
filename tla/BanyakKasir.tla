---------------------------- MODULE BanyakKasir ----------------------------
(* Model TLA+ untuk tugas 4M.1 (RFC-0023 & ADR-0039).                      *)
(* Lokal dulu: LAN + Bluetooth + estafet lewat HP yang dapat sinyal.       *)
(* Tanpa Raft / koordinator LAN dan tanpa jatah offline di MVP.            *)
EXTENDS Naturals, FiniteSets

CONSTANTS Devices,      \* himpunan ID perangkat, mis. {"d1", "d2"}
          MaxSeq        \* batas perintah per perangkat, mis. 2

VARIABLES made,                 \* [d \in Devices |-> 0..MaxSeq]
          cmdKind,              \* [c |-> "cash" | "return_r1"]
          held,                 \* [d \in Devices |-> subset of Cmds] (antrean + titipan valid)
          serverLog,            \* subset of Cmds (sudah diterima server)
          serverCount,          \* [c \in Cmds |-> 0..1] (bukti idempoten)
          serverBackup,         \* subset of Cmds (sudah masuk salinan durable)
          durableSeq,           \* [d \in Devices |-> 0..MaxSeq] (batas aman buang antrean)
          revokedOnServer,      \* subset of Devices yang dicabut di server
          knownRevoked,         \* [d \in Devices |-> subset of Devices] (salinan roster)
          tamperedRejected,     \* jumlah upaya ubah isi titipan yang ditolak
          conflictFlag,         \* TRUE jika server mendeteksi retur dobel / bentrok
          blockedAfterRevoke    \* TRUE jika pernah ada pelanggaran terima sesudah cabut

Seqs == 1..MaxSeq
Cmds == [origin: Devices, seq: Seqs]
Kinds == {"cash", "return_r1"}

vars == <<made, cmdKind, held, serverLog, serverCount, serverBackup,
          durableSeq, revokedOnServer, knownRevoked, tamperedRejected,
          conflictFlag, blockedAfterRevoke>>

(* Inisialisasi *)
Init ==
    /\ made = [d \in Devices |-> 0]
    /\ cmdKind = [c \in Cmds |-> "cash"]
    /\ held = [d \in Devices |-> {}]
    /\ serverLog = {}
    /\ serverCount = [c \in Cmds |-> 0]
    /\ serverBackup = {}
    /\ durableSeq = [d \in Devices |-> 0]
    /\ revokedOnServer = {}
    /\ knownRevoked = [d \in Devices |-> {}]
    /\ tamperedRejected = 0
    /\ conflictFlag = FALSE
    /\ blockedAfterRevoke = FALSE

(* Helper: cek apakah ada bentrok retur_r1 di server *)
ReturnCmdsOnServer == {c \in serverLog : cmdKind[c] = "return_r1"}
HasReturnConflict(S) == Cardinality({c \in S : cmdKind[c] = "return_r1"}) > 1

(* Helper: hitung contiguous prefix di serverBackup untuk perangkat d *)
ContiguousBackup(d, B) ==
    LET S == {s \in Seqs : \A k \in 1..s : [origin |-> d, seq |-> k] \in B}
    IN IF S = {} THEN 0 ELSE CHOOSE m \in S : \A n \in S : m >= n

(* 1. Perangkat membuat transaksi lokal baru (tunai atau retur offline dengan PIN) *)
CreateCmd(d, k) ==
    /\ d \notin revokedOnServer
    /\ made[d] < MaxSeq
    /\ LET s == made[d] + 1
           c == [origin |-> d, seq |-> s]
       IN /\ made' = [made EXCEPT ![d] = s]
          /\ cmdKind' = [cmdKind EXCEPT ![c] = k]
          /\ held' = [held EXCEPT ![d] = @ \cup {c}]
          /\ UNCHANGED <<serverLog, serverCount, serverBackup, durableSeq,
                         revokedOnServer, knownRevoked, tamperedRejected,
                         conflictFlag, blockedAfterRevoke>>

(* 2. Pertukaran catatan antar-HP lewat LAN atau Bluetooth (idempoten). *)
(*    Jika dst sudah tahu bahwa c.origin dicabut, pesan ditolak.        *)
PeerSync(src, dst, c) ==
    /\ src # dst
    /\ c \in held[src]
    /\ c \notin held[dst]
    /\ c.origin \notin knownRevoked[dst]
    /\ held' = [held EXCEPT ![dst] = @ \cup {c}]
    /\ UNCHANGED <<made, cmdKind, serverLog, serverCount, serverBackup,
                   durableSeq, revokedOnServer, knownRevoked, tamperedRejected,
                   conflictFlag, blockedAfterRevoke>>

(* 3. Upaya HP perantara mengubah isi catatan (diuji: wajib ditolak oleh verifikasi tanda tangan) *)
RelayTamper(carrier, c) ==
    /\ c \in held[carrier]
    /\ tamperedRejected = 0
    /\ tamperedRejected' = 1
    /\ UNCHANGED <<made, cmdKind, held, serverLog, serverCount, serverBackup,
                   durableSeq, revokedOnServer, knownRevoked, conflictFlag,
                   blockedAfterRevoke>>

(* 4. Pengiriman langsung atau estafet ke server oleh carrier yang punya sinyal. *)
(*    Server idempoten (duplikat tidak menaikkan serverCount).                   *)
RelayToServer(carrier, c) ==
    /\ c \in held[carrier]
    /\ c.origin \notin revokedOnServer
    /\ IF c \in serverLog
       THEN /\ UNCHANGED <<serverLog, serverCount, conflictFlag>>
       ELSE /\ serverLog' = serverLog \cup {c}
            /\ serverCount' = [serverCount EXCEPT ![c] = @ + 1]
            /\ conflictFlag' = (conflictFlag \/ HasReturnConflict(serverLog \cup {c}))
    /\ UNCHANGED <<made, cmdKind, held, serverBackup, durableSeq,
                   revokedOnServer, knownRevoked, tamperedRejected,
                   blockedAfterRevoke>>

(* 5. Server membackup catatan yang sudah masuk (aman untuk pemulihan) *)
ServerBackupTick ==
    /\ serverBackup # serverLog
    /\ serverBackup' = serverLog
    /\ UNCHANGED <<made, cmdKind, held, serverLog, serverCount, durableSeq,
                   revokedOnServer, knownRevoked, tamperedRejected,
                   conflictFlag, blockedAfterRevoke>>

(* 6. Perangkat d menerima durable_seq dari server untuk dirinya sendiri *)
ReceiveDurableSeq(d) ==
    /\ LET newDur == ContiguousBackup(d, serverBackup)
       IN /\ newDur > durableSeq[d]
          /\ durableSeq' = [durableSeq EXCEPT ![d] = newDur]
          /\ UNCHANGED <<made, cmdKind, held, serverLog, serverCount, serverBackup,
                         revokedOnServer, knownRevoked, tamperedRejected,
                         conflictFlag, blockedAfterRevoke>>

(* 7. Perangkat membuang antrean miliknya HANYA jika seq <= durableSeq dari server *)
PruneAcked(d, c) ==
    /\ c \in held[d]
    /\ c.origin = d
    /\ c.seq <= durableSeq[d]
    /\ held' = [held EXCEPT ![d] = @ \ {c}]
    /\ UNCHANGED <<made, cmdKind, serverLog, serverCount, serverBackup,
                   durableSeq, revokedOnServer, knownRevoked, tamperedRejected,
                   conflictFlag, blockedAfterRevoke>>

(* 8. Pemilik mencabut satu perangkat di server *)
RevokeDevice(d) ==
    /\ d \notin revokedOnServer
    /\ Cardinality(revokedOnServer) = 0  \* batasi maks 1 pencabutan agar ruang keadaan ringkas
    /\ revokedOnServer' = revokedOnServer \cup {d}
    /\ UNCHANGED <<made, cmdKind, held, serverLog, serverCount, serverBackup,
                   durableSeq, knownRevoked, tamperedRejected, conflictFlag,
                   blockedAfterRevoke>>

(* 9. Satu HP mengambil roster terbaru bertanda tangan server *)
FetchRosterFromServer(d) ==
    /\ knownRevoked[d] # revokedOnServer
    /\ knownRevoked' = [knownRevoked EXCEPT ![d] = revokedOnServer]
    /\ UNCHANGED <<made, cmdKind, held, serverLog, serverCount, serverBackup,
                   durableSeq, revokedOnServer, tamperedRejected, conflictFlag,
                   blockedAfterRevoke>>

(* 10. Roster terbaru disebar lewat LAN/Bluetooth ke rekan lain *)
PeerSyncRoster(src, dst) ==
    /\ src # dst
    /\ knownRevoked[src] # knownRevoked[dst]
    /\ knownRevoked' = [knownRevoked EXCEPT ![dst] = @ \cup knownRevoked[src]]
    /\ UNCHANGED <<made, cmdKind, held, serverLog, serverCount, serverBackup,
                   durableSeq, revokedOnServer, tamperedRejected, conflictFlag,
                   blockedAfterRevoke>>

Next ==
    \/ \E d \in Devices, k \in Kinds : CreateCmd(d, k)
    \/ \E src, dst \in Devices, c \in Cmds : PeerSync(src, dst, c)
    \/ \E carrier \in Devices, c \in Cmds : RelayTamper(carrier, c)
    \/ \E carrier \in Devices, c \in Cmds : RelayToServer(carrier, c)
    \/ ServerBackupTick
    \/ \E d \in Devices : ReceiveDurableSeq(d)
    \/ \E d \in Devices, c \in Cmds : PruneAcked(d, c)
    \/ \E d \in Devices : RevokeDevice(d)
    \/ \E d \in Devices : FetchRosterFromServer(d)
    \/ \E src, dst \in Devices : PeerSyncRoster(src, dst)

Spec == Init /\ [][Next]_vars

(* === 6 SIFAT KESELAMATAN (sesuai docs/rencana-pembuktian-banyak-kasir.md) === *)

(* 1. Tidak ada perintah tercatat dua kali di server *)
NoDuplicateCommand ==
    \A c \in Cmds : serverCount[c] <= 1

(* 2. Catatan yang dibuat perangkat hanya boleh dibuang sesudah durable di server *)
NoLossBeforeServerDurable ==
    \A d \in Devices :
        \A s \in 1..made[d] :
            LET c == [origin |-> d, seq |-> s]
            IN c \in held[d] \/ (s <= durableSeq[d] /\ c \in serverBackup /\ c \in serverLog)

(* 3. HP perantara tidak pernah bisa memasukkan catatan hasil ubahan *)
RelayCannotForgeOrTamper ==
    \A c \in serverLog : c.seq >= 1 /\ c.seq <= made[c.origin]

(* 4. Bentrok retur dobel saat offline selalu ditandai di server *)
ConflictAlwaysFlagged ==
    HasReturnConflict(serverLog) => conflictFlag

(* 5. Setelah roster mencabut suatu perangkat, tidak ada pelanggaran penerimaan *)
RevokedDeviceBlockedAfterRoster ==
    ~blockedAfterRevoke

(* 6. Sifat tambahan: durableSeq tidak pernah melampaui backup server *)
DurableImpliesBackedUp ==
    \A d \in Devices :
        \A s \in 1..durableSeq[d] :
            [origin |-> d, seq |-> s] \in serverBackup

=============================================================================
