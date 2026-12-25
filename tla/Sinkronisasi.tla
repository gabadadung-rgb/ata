---------------------------- MODULE Sinkronisasi ----------------------------
(* Satu perangkat kasir -> jaringan/hub -> pusat.                           *)
(* Hash diabstraksikan: isi perintah dianggap tidak berubah.                *)
EXTENDS Naturals, FiniteSets

CONSTANTS MaxSeq,        \* jumlah perintah yang dibuat kasir
          MaxRestore,    \* berapa kali pusat dipulihkan dari backup
          SafePrune      \* TRUE: hapus hanya yang sudah masuk backup

VARIABLES made,     \* nomor terakhir yang disimpan kasir
          held,     \* perintah yang masih disimpan untuk dikirim
          net,      \* kiriman di jalan / di hub
          center,   \* [last, count, skipped]
          backup,   \* salinan center yang aman
          poison,   \* nomor yang tidak bisa diproses
          restores

vars == <<made, held, net, center, backup, poison, restores>>
Seqs == 1..MaxSeq
Empty == [last |-> 0, count |-> [s \in Seqs |-> 0], skipped |-> {}]

Init == /\ made = 0 /\ held = {} /\ net = {}
        /\ center = Empty /\ backup = Empty
        /\ poison \in {{}} \cup {{s} : s \in Seqs}
        /\ restores = 0

\* Simpan struk + antrean dalam satu transaksi
Commit == /\ made < MaxSeq
          /\ made' = made + 1 /\ held' = held \cup {made + 1}
          /\ UNCHANGED <<net, center, backup, poison, restores>>

\* Kirim atau kirim ulang, boleh tidak berurutan
Send(s) == /\ s \in held /\ s > center.last
           /\ net' = net \cup {s}
           /\ UNCHANGED <<made, held, center, backup, poison, restores>>

\* Hub mati atau jaringan putus
Lose(s) == /\ s \in net /\ net' = net \ {s}
           /\ UNCHANGED <<made, held, center, backup, poison, restores>>

\* Pusat hanya menerima nomor berikutnya; sisanya diabaikan/ditahan.
\* Kiriman tetap di net agar duplikat bisa tiba lagi.
Apply(s) == /\ s \in net /\ s = center.last + 1 /\ s \notin poison
            /\ center' = [center EXCEPT !.last = s, !.count[s] = @ + 1]
            /\ UNCHANGED <<made, held, net, backup, poison, restores>>

\* Operator melewati perintah rusak (tombstone)
Skip(s) == /\ s \in net /\ s = center.last + 1 /\ s \in poison
           /\ center' = [center EXCEPT !.last = s, !.skipped = @ \cup {s}]
           /\ UNCHANGED <<made, held, net, backup, poison, restores>>

Backup == /\ backup' = center
          /\ UNCHANGED <<made, held, net, center, poison, restores>>

Restore == /\ restores < MaxRestore /\ restores' = restores + 1
           /\ center' = backup
           /\ UNCHANGED <<made, held, net, backup, poison>>

\* Kasir membuang antrean setelah konfirmasi.
\* Byte perintah yang dilewati disimpan pusat di karantina.
Prune(s) == /\ s \in held
            /\ s <= IF SafePrune THEN backup.last ELSE center.last
            /\ held' = held \ {s}
            /\ UNCHANGED <<made, net, center, backup, poison, restores>>

Next == \/ Commit \/ Backup \/ Restore
        \/ \E s \in Seqs : Send(s) \/ Lose(s) \/ Apply(s) \/ Skip(s) \/ Prune(s)

\* Keadilan kuat: jaringan tidak gagal selamanya untuk nomor yang sama
Fairness == /\ WF_vars(Backup)
            /\ \A s \in Seqs : /\ SF_vars(Send(s)) /\ SF_vars(Apply(s))
                               /\ SF_vars(Skip(s))

Spec == Init /\ [][Next]_vars /\ Fairness

----------------------------------------------------------------------------
AtMostOnce == \A s \in Seqs : center.count[s] <= 1
InOrder    == \A s \in Seqs :
                (s <= center.last) <=> (center.count[s] = 1 \/ s \in center.skipped)
NoLoss     == \A s \in 1..made : s \in held \/ s <= center.last
EventuallyAll == <>[](made = MaxSeq => center.last = MaxSeq)
=============================================================================
