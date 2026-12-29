---------------------------- MODULE BanyakKasir ----------------------------
(* Model TLA+ untuk tugas 4M.1 (RFC-0023 & ADR-0039).                      *)
(* Lokal dulu: LAN + Bluetooth + estafet HP bersinyal, tanpa Raft/jatah.   *)
(* Termasuk: 3 perangkat, kasbon, saldo agen, PIN supervisor offline,      *)
(* karantina penjualan dari HP yang kemudian dicabut, dan uji negatif.     *)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Devices,      \* mis. {"d1", "d2", "d3"}
          MaxSeq,       \* batas perintah per perangkat, mis. 1 atau 2
          CheckSig,     \* TRUE: verifikasi tanda tangan Ed25519 aktif
          CheckRevoke,  \* TRUE: tolak pesan baru dari HP yg sudah diketahui dicabut
          SafePrune,    \* TRUE: buang antrean hanya jika <= durableSeq server
          AllowSupPin,  \* TRUE: fitur PIN supervisor offline aktif (bawaan batas Rp 0)
          AllowPeerSync \* TRUE: pertukaran antar-HP (LAN/Bluetooth) aktif

Sym == Permutations(Devices)

VARIABLES made,                \* [d \in Devices |-> 0..MaxSeq]
          cmdKind,             \* [c |-> "cash" | "return_r1" | "kasbon_k1" | "agent_a1"]
          cmdAuth,             \* [c |-> "none" | "sup_ok" | "sup_over" | "owner"]
          cmdTampered,         \* [c |-> BOOLEAN] (apakah isi pernah diubah kurir)
          held,                \* [d \in Devices |-> subset of Cmds]
          serverLog,           \* subset of Cmds (diterima normal di server)
          serverQuarantine,    \* subset of Cmds (dari HP dicabut -> diperiksa pemilik, TIDAK hilang)
          serverCount,         \* [c \in Cmds |-> 0..2] (bukti idempoten)
          serverBackup,        \* subset of Cmds (sudah aman di salinan backup server)
          durableSeq,          \* [d \in Devices |-> 0..MaxSeq]
          revokedOnServer,     \* subset of Devices yang dicabut di server
          knownRevoked,        \* [d \in Devices |-> subset of Devices] (salinan roster)
          conflictFlag,        \* TRUE jika server mendeteksi bentrok retur/kasbon/agen
          badRevokeAccepted,   \* TRUE jika HP menerima pesan baru dari pengirim yg sudah diketahui dicabut
          badAuthAccepted,     \* TRUE jika perintah berbatas di atas batas lolos tanpa PIN pemilik
          tamperedOnServer     \* TRUE jika server pernah menerima salinan yang sudah dirusak kurir

Seqs == 1..MaxSeq
Cmds == [origin: Devices, seq: Seqs]
Kinds == {"cash", "return_r1", "kasbon_k1", "agent_a1"}
Auths == {"none", "sup_ok", "sup_over", "owner"}

vars == <<made, cmdKind, cmdAuth, cmdTampered, held, serverLog, serverQuarantine,
          serverCount, serverBackup, durableSeq, revokedOnServer, knownRevoked,
          conflictFlag, badRevokeAccepted, badAuthAccepted, tamperedOnServer>>

Init ==
    /\ made = [d \in Devices |-> 0]
    /\ cmdKind = [c \in Cmds |-> "cash"]
    /\ cmdAuth = [c \in Cmds |-> "none"]
    /\ cmdTampered = [c \in Cmds |-> FALSE]
    /\ held = [d \in Devices |-> {}]
    /\ serverLog = {}
    /\ serverQuarantine = {}
    /\ serverCount = [c \in Cmds |-> 0]
    /\ serverBackup = {}
    /\ durableSeq = [d \in Devices |-> 0]
    /\ revokedOnServer = {}
    /\ knownRevoked = [d \in Devices |-> {}]
    /\ conflictFlag = FALSE
    /\ badRevokeAccepted = FALSE
    /\ badAuthAccepted = FALSE
    /\ tamperedOnServer = FALSE

(* Helper: cek apakah jenis perintah adalah aksi berbatas *)
IsBounded(k) == k \in {"return_r1", "kasbon_k1", "agent_a1"}

(* Helper: otorisasi sah untuk aksi offline *)
ValidOfflineAuth(k, a) ==
    IF ~IsBounded(k)
    THEN a = "none"
    ELSE a = "owner" \/ (AllowSupPin /\ a = "sup_ok")

(* Helper: cek bentrok retur dobel, kasbon dobel, atau saldo agen ganda di server *)
HasConflictForKind(S, k) ==
    IsBounded(k) /\ Cardinality({c \in S : cmdKind[c] = k}) > 1

HasAnyConflict(S) ==
    \E k \in {"return_r1", "kasbon_k1", "agent_a1"} : HasConflictForKind(S, k)

(* Helper: awalan berurutan di serverBackup + serverQuarantine *)
SafeOnServer == serverLog \cup serverQuarantine

ContiguousBackup(d, B) ==
    LET S == {s \in Seqs : \A j \in 1..s : [origin |-> d, seq |-> j] \in B}
    IN IF S = {} THEN 0 ELSE CHOOSE m \in S : \A n \in S : m >= n

(* 1. Perangkat membuat transaksi lokal *)
CreateCmd(d, k, a) ==
    /\ d \notin revokedOnServer
    /\ made[d] < MaxSeq
    /\ ValidOfflineAuth(k, a)
    /\ LET s == made[d] + 1
           c == [origin |-> d, seq |-> s]
       IN /\ made' = [made EXCEPT ![d] = s]
          /\ cmdKind' = [cmdKind EXCEPT ![c] = k]
          /\ cmdAuth' = [cmdAuth EXCEPT ![c] = a]
          /\ held' = [held EXCEPT ![d] = @ \cup {c}]
          /\ UNCHANGED <<cmdTampered, serverLog, serverQuarantine, serverCount,
                         serverBackup, durableSeq, revokedOnServer, knownRevoked,
                         conflictFlag, badRevokeAccepted, badAuthAccepted, tamperedOnServer>>

(* 2. Pertukaran catatan antar-HP (LAN / Bluetooth) *)
PeerSync(src, dst, c) ==
    /\ AllowPeerSync
    /\ src # dst
    /\ c \in held[src]
    /\ c \notin held[dst]
    /\ IF c.origin \in knownRevoked[dst]
       THEN IF CheckRevoke
            THEN FALSE  \* PENJAGA AKTIF: tolak pesan baru dari perangkat yang diketahui dicabut
            ELSE /\ badRevokeAccepted' = TRUE
                 /\ held' = [held EXCEPT ![dst] = @ \cup {c}]
       ELSE /\ held' = [held EXCEPT ![dst] = @ \cup {c}]
            /\ UNCHANGED badRevokeAccepted
    /\ UNCHANGED <<made, cmdKind, cmdAuth, cmdTampered, serverLog, serverQuarantine,
                   serverCount, serverBackup, durableSeq, revokedOnServer, knownRevoked,
                   conflictFlag, badAuthAccepted, tamperedOnServer>>

(* 3. Kurir nakal mencoba mengubah isi titipan *)
TamperCmd(carrier, c) ==
    /\ c \in held[carrier]
    /\ c \notin SafeOnServer
    /\ ~cmdTampered[c]
    /\ \A x \in Cmds : ~cmdTampered[x]
    /\ cmdTampered' = [cmdTampered EXCEPT ![c] = TRUE]
    /\ UNCHANGED <<made, cmdKind, cmdAuth, held, serverLog, serverQuarantine,
                   serverCount, serverBackup, durableSeq, revokedOnServer, knownRevoked,
                   conflictFlag, badRevokeAccepted, badAuthAccepted, tamperedOnServer>>

(* 4. Pengiriman langsung atau estafet ke server *)
(*    - Jika tanda tangan tidak valid (CheckSig=TRUE): ditolak *)
(*    - Jika pengirim sudah dicabut di server: masuk serverQuarantine (TIDAK hilang!) *)
(*    - Jika pengirim aktif: masuk serverLog secara idempoten *)
RelayToServer(carrier, c) ==
    /\ c \in held[carrier]
    /\ ~(CheckSig /\ cmdTampered[c])
    /\ tamperedOnServer' = (tamperedOnServer \/ cmdTampered[c])
    /\ IF c \in SafeOnServer
       THEN /\ UNCHANGED <<serverLog, serverQuarantine, serverCount, conflictFlag, badAuthAccepted>>
       ELSE IF c.origin \in revokedOnServer
            THEN /\ serverQuarantine' = serverQuarantine \cup {c}
                 /\ serverCount' = [serverCount EXCEPT ![c] = @ + 1]
                 /\ UNCHANGED <<serverLog, conflictFlag, badAuthAccepted>>
            ELSE /\ serverLog' = serverLog \cup {c}
                 /\ serverCount' = [serverCount EXCEPT ![c] = @ + 1]
                 /\ conflictFlag' = (conflictFlag \/ HasAnyConflict(serverLog \cup {c}))
                 /\ badAuthAccepted' = (badAuthAccepted \/ ~ValidOfflineAuth(cmdKind[c], cmdAuth[c]))
                 /\ UNCHANGED serverQuarantine
    /\ UNCHANGED <<made, cmdKind, cmdAuth, cmdTampered, held, serverBackup,
                   durableSeq, revokedOnServer, knownRevoked, badRevokeAccepted>>

(* 5. Server membackup catatan yang sudah masuk (baik log resmi maupun karantina) *)
ServerBackupTick ==
    /\ serverBackup # SafeOnServer
    /\ serverBackup' = SafeOnServer
    /\ UNCHANGED <<made, cmdKind, cmdAuth, cmdTampered, held, serverLog, serverQuarantine,
                   serverCount, durableSeq, revokedOnServer, knownRevoked, conflictFlag,
                   badRevokeAccepted, badAuthAccepted, tamperedOnServer>>

(* 6. Perangkat d menerima durable_seq dari server untuk dirinya sendiri *)
ReceiveDurableSeq(d) ==
    /\ LET newDur == ContiguousBackup(d, serverBackup)
       IN /\ newDur > durableSeq[d]
          /\ durableSeq' = [durableSeq EXCEPT ![d] = newDur]
          /\ UNCHANGED <<made, cmdKind, cmdAuth, cmdTampered, held, serverLog,
                         serverQuarantine, serverCount, serverBackup, revokedOnServer,
                         knownRevoked, conflictFlag, badRevokeAccepted, badAuthAccepted, tamperedOnServer>>

(* 7. Buang antrean lokal. Jika SafePrune=FALSE, perangkat boleh membuang asal sudah disalin HP lain *)
PruneAcked(d, c) ==
    /\ c \in held[d]
    /\ c.origin = d
    /\ IF SafePrune
       THEN c.seq <= durableSeq[d]
       ELSE (\E p \in Devices : p # d /\ c \in held[p])
    /\ held' = [held EXCEPT ![d] = @ \ {c}]
    /\ UNCHANGED <<made, cmdKind, cmdAuth, cmdTampered, serverLog, serverQuarantine,
                   serverCount, serverBackup, durableSeq, revokedOnServer, knownRevoked,
                   conflictFlag, badRevokeAccepted, badAuthAccepted, tamperedOnServer>>

(* 8. Pemilik mencabut satu perangkat di server *)
RevokeDevice(d) ==
    /\ d \notin revokedOnServer
    /\ Cardinality(revokedOnServer) = 0
    /\ revokedOnServer' = revokedOnServer \cup {d}
    /\ UNCHANGED <<made, cmdKind, cmdAuth, cmdTampered, held, serverLog, serverQuarantine,
                   serverCount, serverBackup, durableSeq, knownRevoked, conflictFlag,
                   badRevokeAccepted, badAuthAccepted, tamperedOnServer>>

(* 9. Satu HP mengambil roster terbaru dari server *)
FetchRosterFromServer(d) ==
    /\ knownRevoked[d] # revokedOnServer
    /\ knownRevoked' = [knownRevoked EXCEPT ![d] = revokedOnServer]
    /\ UNCHANGED <<made, cmdKind, cmdAuth, cmdTampered, held, serverLog, serverQuarantine,
                   serverCount, serverBackup, durableSeq, revokedOnServer, conflictFlag,
                   badRevokeAccepted, badAuthAccepted, tamperedOnServer>>

(* 10. Roster terbaru disebar lewat LAN / Bluetooth ke HP lain *)
PeerSyncRoster(src, dst) ==
    /\ src # dst
    /\ knownRevoked[src] # knownRevoked[dst]
    /\ knownRevoked' = [knownRevoked EXCEPT ![dst] = @ \cup knownRevoked[src]]
    /\ UNCHANGED <<made, cmdKind, cmdAuth, cmdTampered, held, serverLog, serverQuarantine,
                   serverCount, serverBackup, durableSeq, revokedOnServer, conflictFlag,
                   badRevokeAccepted, badAuthAccepted, tamperedOnServer>>

Next ==
    \/ \E d \in Devices, k \in Kinds, a \in Auths : CreateCmd(d, k, a)
    \/ \E src, dst \in Devices, c \in Cmds : PeerSync(src, dst, c)
    \/ \E carrier \in Devices, c \in Cmds : TamperCmd(carrier, c)
    \/ \E carrier \in Devices, c \in Cmds : RelayToServer(carrier, c)
    \/ ServerBackupTick
    \/ \E d \in Devices : ReceiveDurableSeq(d)
    \/ \E d \in Devices, c \in Cmds : PruneAcked(d, c)
    \/ \E d \in Devices : RevokeDevice(d)
    \/ \E d \in Devices : FetchRosterFromServer(d)
    \/ \E src, dst \in Devices : PeerSyncRoster(src, dst)

(* Weak fairness untuk sifat liveness EventuallyConverged *)
Fairness ==
    /\ \A c \in Cmds : \A d \in Devices : WF_vars(RelayToServer(d, c))
    /\ \A src, dst \in Devices, c \in Cmds : WF_vars(PeerSync(src, dst, c))
    /\ WF_vars(ServerBackupTick)
    /\ \A d \in Devices : WF_vars(ReceiveDurableSeq(d))

Spec == Init /\ [][Next]_vars /\ Fairness

(* === SIFAT KESELAMATAN (INVARIANTS) === *)
NoDuplicateCommand ==
    \A c \in Cmds : serverCount[c] <= 1

NoLossBeforeServerDurable ==
    \A d \in Devices :
        \A s \in 1..made[d] :
            LET c == [origin |-> d, seq |-> s]
            IN c \in held[d] \/ (s <= durableSeq[d] /\ c \in serverBackup /\ c \in SafeOnServer)

RelayCannotForgeOrTamper ==
    ~tamperedOnServer

ConflictAlwaysFlagged ==
    HasAnyConflict(serverLog) => conflictFlag

RevokedDeviceBlockedAfterRoster ==
    ~badRevokeAccepted

AuthAlwaysValid ==
    ~badAuthAccepted

DurableImpliesBackedUp ==
    \A d \in Devices :
        \A s \in 1..durableSeq[d] :
            [origin |-> d, seq |-> s] \in serverBackup

(* === SIFAT LIVENESS === *)
(* 1. Semua perintah sah (termasuk dari HP yang kemudian dicabut!) akhirnya masuk SafeOnServer (serverLog atau serverQuarantine). *)
(* 2. Antar-HP yang tidak dicabut akhirnya menyatu pada perintah sah yang belum ter-prune di server. *)
EventuallyConverged ==
    /\ \A d \in Devices :
        \A s \in 1..MaxSeq :
            LET c == [origin |-> d, seq |-> s]
            IN []<> (s > made[d] \/ cmdTampered[c] \/ c \in SafeOnServer)
    /\ \A d1, d2 \in Devices :
        \A c \in Cmds :
            []<> (c.seq > made[c.origin] \/ cmdTampered[c]
                  \/ c.origin \in knownRevoked[d2]
                  \/ (c \in held[d1] => c \in held[d2]))

=============================================================================
