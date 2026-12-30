# Audit lanjutan Bratan 0.6.10

Revisi `a38d00bec9b3` pada Windows x64, 30 Desember 2026. Audit ini memeriksa kode setelah perbaikan dalam [audit sebelumnya](audit-bratan-0.6.10.md). Kode aplikasi dan tes bawaan tetap seperti pada revisi tersebut.

**Prioritas pertama adalah mencegah hilangnya sesi saat pembacaan layout gagal.** Uji dengan berkas valid yang dikunci sementara menghilangkan riwayat panel dan mengganti layout dengan model kosong. Skenario ini memakai server Bratan lokal, berkas uji, dan proses shell khusus tes.

| Urutan | Dampak utama | Bukti |
| --- | --- | --- |
| 1 | Riwayat dan layout hilang | Server, pipe, ConPTY dan berkas asli di direktori uji |
| 2–3 | Salah mengambil workspace jendela lain dan mengganti profil saat impor | Dua klien pipe dan impor ke konfigurasi sementara |
| 4–5 | Tombol masuk ke Find yang tersembunyi dan panel berukuran nol | Model tampilan dan algoritme layout |
| 6–8 | Notifikasi terlewat, status agen lama dan prioritas warna keliru | Server dengan hook sintetis serta penggabungan profil |
| 9–10 | Referensi layout dan encoding include tidak konsisten | Model sesi dan pembacaan berkas |
| 11 | Hot reload saat instalasi baru | Penelusuran kode, belum diuji lewat desktop |

Dua belas skenario tambahan menunjukkan sepuluh masalah berbeda. Nomor 2 dan 4 masing-masing punya dua skenario. Angka ini tidak memasukkan masalah pembersihan direktori pada tes bawaan.

## Reproduksi dan saran perbaikan

### 1. Gagal membaca layout dapat menghapus sesi yang valid

**Tinggi.** [session.rs](../../../crates/server/src/session.rs#L151) baris 151–178, 237–241, 375–376 dan 402–423. Lihat juga [pembersihan snapshot](../../../crates/server/src/session.rs#L46).

- Simpan satu panel, hentikan server, lalu pastikan layout memuat ID 1 dan berkas `1.snap` ada. Buka layout dengan `share_mode(0)` dan mulai server kedua di lokasi uji yang sama. Buka jendela lewat pipe, lepaskan kunci lalu hentikan server.
- Windows mengembalikan kode 32 saat membaca. Server memulihkan nol panel, menghapus `1.snap` **sebelum** kunci dilepas, dan menulis daftar ID kosong ketika berhenti. Kondisi ini juga terjadi pada pengulangan.
- `load_model` mengembalikan `Model::new()` ketika baca gagal. `serve` langsung membersihkan semua riwayat yang tidak tercantum. Penyimpanan berikutnya memakai lokasi layout semula.
- Pisahkan hasil muat sukses, berkas belum ada, galat I/O dan isi rusak. Ulangi baca jika sedang dipakai. Tunda pembersihan serta penulisan ke lokasi lama sampai statusnya jelas. Bila pemulihan gagal, simpan riwayat bersama layout yang dikarantina. Uji bahwa kedua berkas tetap dapat dipulihkan setelah kunci dilepas, termasuk jika server berhenti lebih dahulu.

### 2. Membuat workspace dapat merebut workspace jendela lain

**Tinggi.** [view.rs](../../../crates/client/src/view.rs#L1726) baris 893, 1726–1733 dan 1961–1973. [session.rs](../../../crates/server/src/session.rs#L499) baris 499–525 dan 842–881.

A menyiapkan perintah membuat workspace dari workspace 1. Sebelum server memproses perintah itu, B membuka jendela dan memperoleh workspace 2. Snapshot tersebut membuat A mengirim `AttachWindow(2)`. Saat workspace 3 milik A muncul, A tidak mengirim apa pun lagi. Pada uji dua koneksi sungguhan, A berakhir di 2 dan B menerima `WorkspaceTaken`. Urutan kejadian diatur secara deterministik. Frekuensi dalam pemakaian normal belum diukur.

`awaiting_new_ws` hanya menyimpan boolean. ID baru pertama yang tampak dianggap milik peminta. Kaitkan hasil pembuatan dengan permintaan dan berikan ID hasil ke klien pembuat. Bedakan tindakan pengguna dari pembuatan otomatis workspace konfigurasi yang tidak perlu dipilih. Uji dua urutan kedatangan dan pilihan melalui palet.

### 3. Impor Windows Terminal mengalahkan profil dari include relatif

**Tinggi bila profil mengatur perintah kerja.** [wt.rs](../../../crates/config/src/wt.rs#L603) baris 603–620, 671–692. [lib.rs](../../../crates/config/src/lib.rs#L564) dan [keys.rs](../../../crates/config/src/keys.rs#L209).

Buat config dengan `config-file = audit-profile.inc` dan jalankan impor dari direktori lain. Include menetapkan profil `Work` dengan perintah `mine.exe` dan menjadikannya default. Windows Terminal menyediakan `Work` dengan perintah `wt.exe` serta profil default `Extra`. Impor melaporkan dua profil baru. Setelah muat ulang, perintah efektif `Work` menjadi `wt.exe` dan default menjadi `Extra`. Isi include tetap utuh.

`plan_import` memanggil parser dengan jalur literal `config`. Akibatnya include dicari relatif terhadap direktori kerja proses. Teruskan lokasi config sebenarnya dari `import`, pertahankan profil yang sudah ada dan beri tahu pengguna bila include wajib gagal dibaca. Uji bahwa hanya `Extra` ditambahkan dan impor kedua tidak mengubah hasil.

### 4. Find masih mengambil input setelah panelnya hilang dari tampilan

**Sedang.** [view.rs](../../../crates/client/src/view.rs#L608) baris 608–650, 1405–1468 dan 1713–1764. [app.rs](../../../crates/client/src/app.rs#L778) baris 778–782, 1615–1622 dan 3442–3448.

Buka Find di panel 2, ketik `abc`, lalu klik tab berisi panel 3. Setelah snapshot baru, fokus berada di 3 dan panel 2 tidak terlihat. Tombol `a` menghasilkan `Search(Set("abca"))` ke panel 2. Uji kedua menunjukkan Find tetap tersimpan setelah koneksi dibentuk ulang. Renderer hanya menggambar kotak untuk panel terlihat, sedangkan pemroses tombol memeriksa Find terlebih dahulu.

Tutup pencarian saat target keluar dari tampilan atau pulihkan hanya saat panel asal terlihat lagi. Bersihkan status lokal saat koneksi berganti. Kirim `SearchCmd::Close` ketika panel asal masih dapat dijangkau agar sorotan server ikut hilang. Uji klik tab, penutupan panel, zoom dan input IME.

### 5. Split bertingkat bisa menyisakan panel selebar nol piksel

**Sedang.** [model.rs](../../../crates/proto/src/model.rs#L148) baris 148–193 dan [view.rs](../../../crates/client/src/view.rs#L1525) baris 1525–1534 dan 1630–1634.

Buat tiga panel horizontal dengan susunan `((1, 2), 3)`, rasio luar 0,1, lebar 120 piksel, celah 1 piksel dan lebar minimum 20 piksel per panel. Lebar hasil adalah **19, 0, 99**. Ruang untuk memenuhi minimum hanya 62 piksel. Pembagian terluar menyisihkan 20 piksel untuk cabang yang memerlukan 41.

Hitung kebutuhan minimum tiap cabang dari bawah ke atas. Pada sumbu pembagian jumlahkan kedua minimum dan celah. Pada sumbu lain ambil maksimum. Pakai batas ini juga untuk divider. Uji kedua sumbu dan pertahankan perilaku yang terdefinisi saat ruang benar-benar kurang.

### 6. Hasil agen dapat dianggap sudah terlihat di balik Settings

**Sedang.** [view.rs](../../../crates/client/src/view.rs#L436) baris 436–457, 1274–1281 dan 1684–1703. [app.rs](../../../crates/client/src/app.rs#L2641), [session.rs](../../../crates/server/src/session.rs#L1034) dan [state.rs](../../../crates/agent/src/state.rs#L92).

Dengan jendela aktif dan panel sudah berlangganan frame, buka Settings lalu kirim `TurnEnd`. Model tetap berlangganan panel yang tertutup. Server melaporkan `Done` dengan `attention=false`, `unread=false`, dan tidak ada `Notify` selama pengamatan 250 ms setelah snapshot. Penelusuran renderer memastikan Settings menutupi panel. Tes memakai model tampilan dan pipe, tanpa mengamati toast Windows.

Bedakan panel yang menerima frame dari panel yang benar-benar ditampilkan. Pertahankan ukuran terminal di balik Settings. Saat kembali ke terminal, akui hasil yang sudah terlihat dan pertahankan status `Ask` sampai dijawab.

### 7. Agen yang hanya dikenali dari hook tetap bekerja setelah shell dimulai ulang

**Sedang.** [session.rs](../../../crates/server/src/session.rs#L1133) baris 1133–1178 dan [pane.rs](../../../crates/server/src/pane.rs#L742) baris 742–776.

Kirim hook `Working` ke panel `cmd.exe` tanpa proses agen yang dikenali pemindai. Jalankan `exit 37`, tunggu status keluar, lalu kirim `Restart`. Agen tetap `Working` setelah keluar dan 1,5 detik setelah restart berhasil. Pemindai hanya mengirim event jika hasil berubah. Di sini hasil tetap kosong.

Bersihkan status agen lama pada batas pergantian proses, termasuk representasi di model. Jika status hasil terakhir perlu terlihat sesudah keluar, tentukan kebijakannya dan pastikan shell baru mulai tanpa agen lama. Uji juga agen yang benar-benar terdeteksi oleh pemindai.

### 8. Mengatur ulang satu warna dapat menonaktifkan warna eksplisit lainnya

**Sedang.** [keys.rs](../../../crates/config/src/keys.rs#L52) baris 52–73 dan [profiles.rs](../../../crates/client/src/profiles.rs#L21) baris 21–26.

Bandingkan `foreground = #112233` diikuti `background =` kosong dengan urutan terbalik. Keduanya menghasilkan foreground RGB (17, 34, 51). Hanya urutan pertama membuat `colors_set=false` dan memilih skema Windows Terminal pada tahap penggabungan profil. Dampak visual bergantung pada tersedianya skema tersebut.

Lacak status eksplisit untuk tema, foreground, background dan palet secara terpisah. Gabungkan status sesudah semua entri diterapkan. Uji reset dan perubahan urutan dengan dan tanpa tema.

### 9. Layout dengan tab aktif yang tidak ada lolos validasi

**Ketahanan pemulihan.** [model.rs](../../../crates/server/src/model.rs#L598) baris 598–631 dan [view.rs](../../../crates/client/src/view.rs#L1502) baris 1502–1508 dan 1751–1759.

Pada JSON yang dihasilkan model, ubah hanya `active_tab` dari 1 menjadi 99. Parser menerima daftar tab `[1]` dengan tab aktif 99 dan menyiapkan satu proses untuk dipulihkan. Pencarian tab aktif di client tidak menghasilkan tab. Tidak ditemukan bukti penyimpan normal menghasilkan JSON seperti ini.

Pulihkan referensi aktif yang hilang ke tab valid pertama dalam workspace, dengan peringatan. Gunakan `None` untuk workspace kosong. Hindari membuang seluruh sesi hanya karena satu referensi dapat diperbaiki.

### 10. File UTF-16 yang bekerja sebagai config utama gagal sebagai include

**Kompatibilitas.** [lib.rs](../../../crates/config/src/lib.rs#L432) baris 432–465 dan 577–584.

File UTF-16LE dengan BOM dan `font-size = 19` terbaca sebagai 19 jika dibuka langsung. Melalui `config-file` nilainya kembali ke 12 dan ada satu diagnostik. Jalur include memakai `read_to_string`. Pada include opsional, cabang galat juga menekan kesalahan pembacaan.

Gunakan decoder yang sama untuk kedua jalur atau nyatakan batas UTF-8 pada include secara eksplisit. Bedakan berkas opsional yang hilang dari berkas yang ada dan gagal dibaca. Dukungan UTF-16 untuk include belum ditemukan sebagai persyaratan eksplisit.

### 11. Pemantauan config dapat terlewat pada instalasi baru

**Temuan statis.** [reload.rs](../../../crates/client/src/reload.rs#L81) baris 81–112, [migration.rs](../../../crates/config/src/migration.rs#L8) baris 8–19 dan [app.rs](../../../crates/client/src/app.rs#L1038) baris 1038–1054 dan 5129.

Jika direktori config belum ada ketika `start` dipanggil, pendaftaran watcher dilewati. Migrasi tanpa profil lama tidak membuat direktori ini. Impor lewat palet mengandalkan watcher, sedangkan penyimpanan Settings memanggil reload langsung. Tidak terlihat pendaftaran ulang saat direktori kemudian dibuat.

Uji di profil baru dengan direktori roaming dan lokal berbeda. Jika terkonfirmasi, buat direktori sebelum mengaktifkan watcher atau daftarkan setelah penulisan pertama. Muat ulang secara langsung setelah impor berhasil. Skenario desktop ini masih perlu diverifikasi.

## Optimisasi berisiko rendah

Pengukuran memakai penghitung panggilan `alloc`, `alloc_zeroed` dan `realloc` pada allocator Rust, profil debug, satu thread tes. Satuan di bawah adalah **jumlah panggilan per operasi**. Angka ini tidak mengukur byte, waktu frame atau performa rilis.

| Operasi | Sampel | Saat ini | Percobaan |
| --- | --- | ---: | ---: |
| Kumpulkan ID panel | 8 / 32 / 64 daun | 10 / 36 / 69 | 2 / 4 / 5 |
| Susun baris agen dan posisinya | 1 / 8 / 32 agen | 11 / 56 / 208 | 7 / 30 / 107 |
| Salin satu snapshot | 1 / 8 / 32 agen | 12 / 54 / 198 | Belum diuji di pemanggil |
| Parse baris `font-size = 14` berulang | 0 / 1 / 10 / 100 baris | 166 / 332 / 1.819 / 16.672 | Belum diuji setelah perubahan |

1. **Gunakan satu vektor untuk penelusuran pohon.** [PaneNode::leaves](../../../crates/proto/src/model.rs#L78) membuat vektor di tiap daun dan menggabungkannya saat rekursi kembali. Percobaan memakai satu `Vec` dengan urutan kiri lalu kanan. Urutan ID sama pada pohon uji yang terus membagi panel pertama. Tambahkan pengujian pohon seimbang dan campuran sumbu.
2. **Susun daftar agen sekali per render sidebar.** [agent_rects](../../../crates/client/src/view.rs#L1236) membuat dan mengurutkan baris, kemudian [render](../../../crates/client/src/app.rs#L3378) meminta `agent_rows()` lagi di baris 3392. Percobaan menghitung posisi dari baris yang sama. ID, data agen dan persegi panjang cocok untuk sampel satu agen per tab dengan waktu berbeda. Pertahankan aturan prioritas dan uji hit target setelah perubahan urutan.
3. **Pinjam snapshot saat menandai panel yang akan ditutup.** [mark_closing](../../../crates/client/src/app.rs#L1248) menyalin seluruh snapshot sebelum memeriksa pesan. [run_out](../../../crates/client/src/app.rs#L1064) memanggilnya juga untuk aksi tanpa penutupan, termasuk input Find. Pinjam `self.view.snapshot()` dan ubah hanya `self.closing`. Pengukuran di atas hanya menghitung biaya clone.
4. **Bangun default config hanya saat diperlukan.** [keys::apply](../../../crates/config/src/keys.rs#L8) membuat `Config::default()` untuk tiap entri yang diteruskan oleh [parse_str](../../../crates/config/src/lib.rs#L507). Satu default memicu 162 panggilan dan memproses [37 keybind](../../../crates/config/src/keybind.rs#L340). Pindahkan pembuatan default ke cabang reset atau sediakan default bersama per pemuatan. Pertahankan reset nilai kosong dan urutan override dari include. Uji ulang konfigurasi nyata sebelum menyimpulkan besarnya percepatan.

## Verifikasi

Tes dilakukan berurutan pada `target/` standar, dua job build dari empat prosesor logis, profil debug, Cargo offline dengan lockfile, `TEMP`, `TMP`, `TMPDIR` dan data aplikasi uji di `.temp`. Tidak ada perubahan ambang waktu atau penghentian proses Bratan pengguna.

**Tes fungsional bawaan** mencakup 813 tes berbeda yang lulus setidaknya sekali, satu gagal konsisten dan tujuh diabaikan oleh proyek (lima WSL dan dua COM). Ini hasil gabungan sejumlah perintah. Perintah tunggal `scripts/test.ps1 Functional` gagal mengganti `target/debug/bratan.exe` yang sedang digunakan, dengan kode Windows 5.

| Bagian | Hasil teramati |
| --- | --- |
| `cargo test --offline --locked --workspace --exclude bratan-client --no-fail-fast` dengan satu thread dan tiga tes latensi server disaring | 392 lulus, 3 gagal awal, 5 diabaikan. Ketiga kegagalan lulus pada pengulangan |
| `cargo test --offline --locked --workspace --lib -- --test-threads=1` | 13 lulus, 2 diabaikan. Hanya 4 kelulusan client ditambahkan karena 9 tes server sudah dihitung |
| 23 biner tes integrasi client yang baru dibangun Cargo, dijalankan dari `crates/client` | 386 lulus, 1 gagal |
| Modul `palette`, `link`, `smoke` dan `version` lewat target example sementara dengan `CARGO_BIN_EXE_bratan` menunjuk executable baru di `target/debug/build/bratan-client/*/out` | 28 lulus |
| `cargo clippy --offline --locked --workspace --all-targets -- -D warnings` | Lulus |

**Kegagalan konsisten pada tes Settings.** [settings.rs](../../../crates/client/tests/settings.rs#L724) gagal dua kali di baris 725 dengan kode 145, `DirectoryNotEmpty`. Kedua pembacaan ulang `paste-warning` sudah lulus. Setelah tes menghapus config, `config.bratan.lock` berukuran nol masih ada di kedua direktori uji. [lock_writer](../../../crates/config/src/edit.rs#L159) mempertahankannya agar penulis memakai kunci yang sama. Perbaiki pembersihan di fixture tes setelah semua penulis selesai. Pertahankan mekanisme kunci aplikasi.

**Kegagalan berubah saat diulang.** `claude_events_map_to_states` gagal dua kali pada `SessionStart`, lalu keenam tes hook lulus bersama. `claude_notification_becomes_ask_with_message` dan `shift_enter_reaches_console_reader` lulus pada pengulangan pertama. Tes Shift+Enter semula gagal menunggu teks `ready` sebelum pengiriman tombol. Penyebab ketidakstabilan belum terisolasi.

**Empat tes latensi terpisah** dijalankan dengan `CI` tidak disetel. P99 tunggu input saat banjir output adalah 380,1 µs, dengan pencarian 779,2 µs, dan perjalanan pulang-pergi lewat pipe 1,2574 ms. Ketiganya lulus. Median tunggu UI pada tiga percobaan berurutan adalah 1.163 µs (31 frame, gagal), 457 µs (24 frame, lulus) dan 459 µs (23 frame, lulus). [Batas lokal](../../../crates/client/tests/latency.rs#L90) di bawah 1.000 µs. Ada proses lain yang aktif selama audit. Data ini belum cukup untuk menyimpulkan regresi performa.

**Reproduksi tambahan lokal.** Di workspace audit ini, jalankan `& .\.temp\Review-Bratan.ps1` untuk mengulang 12 skenario dan dua pengukuran alokasi. Skrip memakai `.temp/scan_bratan_0610.rs` sebagai example sementara pada crate client. Asersi menyatakan perilaku yang diharapkan setelah perbaikan. Pada revisi audit, kedua pengukuran lulus dan 12 asersi gagal, sehingga Cargo keluar dengan kode 101. Hasil ini terpisah dari tes bawaan. Skrip, sumber probe dan log `.temp/review-*.log` hanya tersedia lokal. Langkah dan data reproduksi di atas tetap dapat digunakan tanpa berkas sementara.

Cakupan pemeriksaan meliputi tujuh crate workspace, terutama sesi, tampilan, model, mesin status agen, konfigurasi dan impor. Pemeriksaan tidak mencakup seluruh kode vendor, pemasang, pengujian desktop manual lintas monitor, WSL atau aktivasi COM. Angka alokasi berasal dari percobaan terpisah tanpa memasang perubahan ke aplikasi.
