# Bratan — tindak lanjut audit 0.6.10

[Audit lengkap](docs/audit-bratan-0.6.10.md) memuat bukti, langkah reproduksi dan hasil pengukuran. Nomor 1–7 dan huruf A–D mengikuti laporan. Tandai setiap butir setelah perubahan dan pengujiannya selesai.

## Fase 1 — Cegah salah input, panic dan hilangnya perubahan Settings

- [x] **[1. Fokus panel saat zoom](docs/audit-bratan-0.6.10.md#1-fokus-dan-panel-yang-diperbesar-bisa-berbeda)** — Selaraskan `focused` dan `zoomed` saat fokus berpindah dan saat memuat layout lama. Uji Next, Previous, klik agen dan buka ulang sesi. Panel tujuan input harus terlihat dan menerima frame.
- [x] **[2. Posisi gulir tab](docs/audit-bratan-0.6.10.md#2-posisi-gulir-tab-lama-bisa-menyebabkan-panic)** — Reset posisi gulir saat workspace dilepas. Dengan 12 tab dan empat slot terlihat, pastikan `bar_slots()` aman dipanggil sebelum dan sesudah snapshot berikutnya. Uji Settings aktif dan di latar. Pertahankan gulir manual selama workspace tetap sama.
- [x] **[3. Penyimpanan Settings](docs/audit-bratan-0.6.10.md#3-dua-perubahan-settings-yang-berbeda-bisa-saling-menimpa)** — Lindungi seluruh transaksi baca, ubah dan simpan lintas proses di `edit::write`. Uji dua penulis yang tumpang tindih. Jika keduanya sukses, `font-size = 16` dan `paste-warning = false` harus tersimpan bersama. Periksa juga impor profil, komentar, encoding, symlink dan file hanya-baca.

**Verifikasi fase 1.** Lulus 38 tes model, 112 tes tampilan, 129 tes konfigurasi dan 11 tes unit pustaka. Dua tes COM diabaikan. Clippy lulus untuk seluruh workspace. Windows mengunci `target/debug/bratan.exe`, sehingga 112 tes tampilan dijalankan langsung dari biner tes terbaru yang dibuat Cargo di target standar. Penyimpanan memakai file pendamping `.bratan.lock` dengan batas tunggu 500 ms. Pemeriksaan perubahan oleh editor luar dilakukan tepat sebelum penggantian file.

## Fase 2 — Pulihkan ukuran, proses dan konfigurasi sesi

- [x] **[4. Ukuran saat workspace kembali](docs/audit-bratan-0.6.10.md#4-workspace-kembali-dengan-jumlah-kolom-milik-jendela-lain)** — Kosongkan cache `sent_size` saat jendela menerima workspace. Uji perpindahan A → B → A melalui pipe. Frame server harus berukuran 124 × 35 → 74 × 35 → 124 × 35 tanpa Resize berulang pada snapshot identik.
- [x] **[5. Restart shell](docs/audit-bratan-0.6.10.md#5-enter-menghapus-status-gagal-tanpa-memulai-shell)** — Hapus status keluar hanya setelah proses berhasil berjalan. Uji executable yang hilang, kegagalan restart PTY, Enter berulang dan percobaan ulang yang berhasil. Pastikan `List` tidak melaporkan shell aktif dengan PID 0.
- [x] **[6. Opsi panel setelah pemulihan](docs/audit-bratan-0.6.10.md#6-pemulihan-sesi-mengabaikan-tiga-opsi-panel)** — Tentukan apakah `restore_effects` mengikuti konfigurasi saat server dimulai atau opsi terakhir per panel. Terapkan pilihan itu untuk `scrollback-limit`, `image-storage-limit` dan `agent-detect`. Uji layout lama, batas gambar 16 MiB, satu aturan deteksi tambahan dan riwayat aktual di atas 10.000 baris.

**Verifikasi fase 2.** Dua klien lewat pipe menerima frame 124 × 35 → 74 × 35 → 124 × 35 dan snapshot identik tidak mengirim Resize lagi. Lulus 114 tes tampilan dari biner tes terbaru di target standar karena Windows masih mengunci bratan.exe. Empat tes regresi server lulus, termasuk percobaan ulang setelah executable atau direktori kerja kembali dan akses ke baris pertama setelah memulihkan 11.000 baris. Layout menyimpan tiga opsi terakhir tiap panel tanpa environment. Layout lama tetap memakai 10.000 baris, 320 MiB dan tanpa aturan tambahan.

## Fase 3 — Pertahankan status agen saat paste dibatalkan

- [x] **[7. Paste Warning dan status Ask](docs/audit-bratan-0.6.10.md#7-cancel-menghapus-tanda-agen-menunggu-jawaban)** — Panggil `typed` untuk paste setelah teks diteruskan ke PTY. Pastikan Cancel, Esc dan tombol tutup mempertahankan `(Asking, true)`. Uji paste terkonfirmasi, satu baris dan Paste Warning Off. Masing-masing harus mengirim teks tepat sekali ke panel asal dan memperbarui status agen.

**Verifikasi fase 3.** Lulus 10 tes clipboard dan dialog dari biner tes Cargo, serta tes panel, status agen dan antrean lambat lewat pipe. Cancel, Esc dan tutup tidak mengirim konfirmasi. Permintaan tanpa jawaban dan paste kosong mempertahankan Asking. Konfirmasi, satu baris dan Paste Warning Off menghasilkan satu penulisan ke panel asal dan menghapus tanda perhatian.

## Fase 4 — Kurangi penyalinan dan alokasi saat mengirim dan menggambar frame

- [x] **[A. Pengiriman event](docs/audit-bratan-0.6.10.md#a-pindahkan-event-asli-ke-penerima-terakhir)** — Pindahkan event asli ke penerima terakhir di `Server::pane_event`. Uji nol, satu dan beberapa penerima serta antrean penuh. Untuk satu penerima, pastikan tidak ada klon event dan urutan upload gambar, frame, lalu Ready tetap benar.
- [x] **[C. Warna antarmuka](docs/audit-bratan-0.6.10.md#c-ambil-dua-warna-tanpa-membangun-palet)** — Ambil warna teks dan latar di `App::render` tanpa membuat palet 256 entri. Bandingkan warna sebelum dan sesudah untuk profil tanpa skema, skema yang hilang dan pergantian tema. Pastikan panel baru dan `SetColors` tetap menerima palet lengkap.

**Verifikasi fase 4.** Lulus 115 tes tampilan dan lima tes pengiriman, urutan gambar dan antrean. Pada 0, 1 dan 3 penerima, jumlah salinan adalah 0, 0 dan 2. Median debug pembentukan satu pesan gambar (31 sampel) turun dari 426,1 ke 0,3 µs untuk 512 × 512 dan dari 6.304,5 ke 0,4 µs untuk 1.920 × 1.080. Pengambilan dua warna dengan skema turun dari 18,14 ke 0,57 µs dan tanpa skema dari 15,95 ke 0,17 µs (median 11 kelompok × 10.000 panggilan). Angka ini hanya mengukur fungsi terkait, di luar IPC dan GPU.

## Fase 5 — Optimalkan indikator agen dan penyimpanan layout

- [x] **[B. Indikator perhatian](docs/audit-bratan-0.6.10.md#b-hitung-indikator-dari-panel-yang-membutuhkan-perhatian)** — Hitung indikator dari panel dengan `attention = true`. Cocokkan hasil dengan implementasi lama pada 8.192 kombinasi, perpindahan tab dan pelepasan agen. Pertahankan urutan sidebar, ikon dan animasi. Bandingkan waktu pada 8, 64 dan 256 tab dengan beban agen yang sama.
- [x] **[D. Penulisan layout](docs/audit-bratan-0.6.10.md#d-hindari-menulis-ulang-layout-ketika-hanya-status-sementara-berubah)** — Pisahkan penanda perubahan permanen dari revisi snapshot. Hitung operasi simpan saat hanya status agen atau tanda belum dibaca berubah. Targetnya nol penulisan tambahan. Uji perubahan judul, direktori, struktur tab, urutan workspace, percobaan ulang setelah gagal dan penyimpanan terakhir saat server berhenti.

**Verifikasi fase 5.** Himpunan indikator cocok pada 8.192 kombinasi, sesudah memindahkan tab dan sesudah melepas agen. Perubahan tanda belum dibaca dan status Ask sebelumnya mengganti file layout dengan isi identik. Setelah perbaikan, tidak ada penulisan tambahan selama server berjalan. Uji revisi layout, percobaan ulang, penundaan simpan dan simpan terakhir saat berhenti lulus.

Median waktu menghitung himpunan indikator dalam µs per panggilan, sebelum → sesudah. Beban debug sama dengan audit, 11 kelompok untuk setiap kombinasi. Pengukuran ini tidak mencakup penggambaran frame.

| Tab | Tanpa agen | Satu agen tiap 16 tab | Semua tab |
| ---: | ---: | ---: | ---: |
| 8 | 13,87 → 0,33 | 16,09 → 3,11 | 56,51 → 40,04 |
| 64 | 166,15 → 1,57 | 81,53 → 12,45 | 453,23 → 350,64 |
| 256 | 1.404,00 → 5,67 | 947,88 → 117,50 | 2.908,50 → 1.832,69 |

**Pemeriksaan akhir fase 2–5.** Lulus 127 tes integrasi server, 36 tes agen dan protokol, 181 tes klien dan 13 tes unit pustaka. Dua tes COM diabaikan. Clippy lulus untuk seluruh workspace. Pada pengujian awal, p99 perjalanan pulang-pergi input lewat pipe 3,95 ms melebihi batas 3 ms. Tiga percobaan terpisah menghasilkan 2,68, 1,82 dan 4,82 ms. Pengulangan seluruh 57 tes sesi lulus dengan batas asli. Uji latensi UI mencatat median 724 µs untuk 35 frame. Windows masih mengunci executable utama sehingga pengujian klien memakai biner terbaru hasil Cargo di target standar.

## Verifikasi tiap fase

Tambahkan tes regresi untuk setiap bug. Jalankan [rangkaian tes terkait](README.md#choosing-a-test-suite) secara berurutan dan catat hasilnya. Untuk optimisasi, bandingkan sebelum dan sesudah pada profil debug dengan beban yang sama. Pisahkan waktu fungsi yang diukur dari performa aplikasi secara keseluruhan.
