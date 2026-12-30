# Bratan 0.6.10 — rencana perbaikan audit lanjutan

**Fase 1–6 selesai.** Verifikasi akhir di bagian bawah. Semua pekerjaan [audit sebelumnya](docs/audit-bratan-0.6.10.md) sudah selesai. Hasil verifikasinya tersimpan di `TODO.md` pada commit `b1d4668`.

Pada `28a7d64`, 12 skenario [audit lanjutan](docs/audit-bratan-0.6.10-lanjutan.md) mengonfirmasi **10 temuan**. Nomor 2 dan 4 masing-masing memiliki dua skenario. Nomor 11 kemudian terkonfirmasi lewat uji jendela pada fase 3. Kegagalan pembersihan tes Settings dan empat usulan optimisasi dihitung terpisah.

## Fase 1 — Lindungi layout dan riwayat saat pemulihan

- [x] **[1. Layout gagal dibaca](docs/audit-bratan-0.6.10-lanjutan.md#1-gagal-membaca-layout-dapat-menghapus-sesi-yang-valid)** — Server mencoba membaca ulang hingga lima kali dengan jeda 50 ms saat berkas terkunci. Jika pembacaan atau karantina gagal, sesi sementara berjalan tanpa memuat, membersihkan atau menyimpan data di lokasi lama sampai server dimulai ulang. Layout rusak dan riwayatnya disimpan sebagai `layout.json.bad` dan `layout.json.bad.scrollback/` dengan nomor tambahan bila sudah ada cadangan.
- [x] **[9. Tab aktif tidak valid](docs/audit-bratan-0.6.10-lanjutan.md#9-layout-dengan-tab-aktif-yang-tidak-ada-lolos-validasi)** — `Model::from_json` mencatat peringatan dan memilih tab pertama dalam workspace bila tab aktif hilang atau milik workspace lain. Workspace kosong kembali ke `None`. Referensi struktur panel yang rusak tetap ditolak.

**Verifikasi fase 1.** Lima tes regresi dan dua skenario audit lokal lulus. Uji kunci Windows mencakup pelepasan saat percobaan ulang, sebelum server berhenti dan setelah server berhenti. Panel 1 dan riwayatnya pulih. Uji karantina mencakup kegagalan pemindahan dan cadangan berulang. Tab aktif yang salah (99) kembali ke tab 1 dan hasilnya bertahan setelah simpan ulang.

Di `bratan-server`, 181 tes fungsional lulus, lima tes WSL diabaikan dan Clippy lulus untuk semua target. Dua kali pengujian lengkap gagal pada latensi pipe dengan p99 35,4031 dan 3,0064 ms. Uji pencarian terpisah juga sempat gagal dengan waktu tunggu maksimum 5,2242 ms. Ketiga tes latensi kemudian lulus bersama dengan ambang asli dan p99 pipe 2,2102 ms.

## Fase 2 — Pertahankan pilihan workspace dan profil pengguna

- [x] **[2. Pembuatan workspace](docs/audit-bratan-0.6.10-lanjutan.md#2-membuat-workspace-dapat-merebut-workspace-jendela-lain)** — Ganti `awaiting_new_ws` dengan balasan server yang mengaitkan ID workspace baru dengan permintaan pembuat. Pilih workspace untuk aksi pengguna, termasuk lewat palet. Pembuatan otomatis dari konfigurasi harus mempertahankan pilihan jendela.
  - Uji kedua urutan kedatangan snapshot lewat dua klien pipe. Bila B mendapat 2 dan A membuat 3, A harus membuka 3 dan B tetap di 2 tanpa `WorkspaceTaken`. Uji juga permintaan gagal dan koneksi ulang.
- [x] **[3. Impor profil Windows Terminal](docs/audit-bratan-0.6.10-lanjutan.md#3-impor-windows-terminal-mengalahkan-profil-dari-include-relatif)** — Teruskan jalur konfigurasi sebenarnya dari `wt::import` ke `plan_import` dalam transaksi `edit::write`. Laporkan kegagalan include wajib dan batalkan impor sebelum menulis perubahan.
  - Jalankan impor dari direktori lain. Pastikan hanya `Extra` yang ditambahkan, `Work` tetap menjadi profil default dengan perintah `mine.exe` dan isi include tetap sama. Impor kedua harus menambahkan nol profil.

**Verifikasi fase 2.** Pada `1aae949`, `NewWorkspace.attach` membedakan aksi pengguna dari inisialisasi otomatis. Server mengirim `WindowAttached` ke pembuat sebelum snapshot. Protokol naik ke 11. Dua klien pipe lulus dalam kedua urutan. Saat B memperoleh 2 lebih dahulu, A memperoleh 3 dan B tetap di 2. Permintaan gagal, koneksi ulang, palet dan konfigurasi otomatis juga diuji. Pada `ef92b83`, impor dengan include relatif hanya menambah `Extra`, mempertahankan `Work:mine.exe` sebagai default dan menambah nol profil pada pengulangan. Include wajib yang hilang membatalkan penulisan config dan tema.

## Fase 3 — Perbaiki konfigurasi dan tes Settings

- [x] **[Pembersihan tes Settings](docs/audit-bratan-0.6.10-lanjutan.md#verifikasi)** — Di `crates/client/tests/settings.rs`, bersihkan `config.bratan.lock` milik tes setelah semua penulis selesai. Pertahankan kunci aplikasi di `edit::lock_writer`. Ulangi tes `paste_warning_mouse_and_keyboard_edits_survive_reopening_the_config` dua kali. Kedua nilai harus terbaca benar dan direktori uji terhapus tanpa galat 145.
- [x] **[10. Encoding include](docs/audit-bratan-0.6.10-lanjutan.md#10-file-utf-16-yang-bekerja-sebagai-config-utama-gagal-sebagai-include)** — Untuk konsistensi, gunakan `decode` yang sama untuk konfigurasi utama dan include. Abaikan hanya `NotFound` untuk include opsional. Laporkan sumber galat lain. Uji UTF-8 dan UTF-16 LE/BE dengan BOM, urutan override serta impor fase 2. Nilai `font-size = 19` harus sama melalui kedua jalur.
- [x] **[8. Prioritas warna](docs/audit-bratan-0.6.10-lanjutan.md#8-mengatur-ulang-satu-warna-dapat-menonaktifkan-warna-eksplisit-lainnya)** — Lacak tema, foreground, background dan palet secara terpisah di parser. Hitung `colors_set` dari pengaturan yang masih aktif. Dengan kedua urutan `foreground = #112233` dan `background =` kosong, warna eksplisit tetap menang atas skema Windows Terminal. Uji dengan tema, tanpa tema dan setelah semua warna direset.
- [x] **[11. Verifikasi hot reload pada instalasi baru](docs/audit-bratan-0.6.10-lanjutan.md#11-pemantauan-config-dapat-terlewat-pada-instalasi-baru)** — Gunakan profil tanpa konfigurasi lama dengan `APPDATA` dan `LOCALAPPDATA` berbeda. Mulai tanpa direktori konfigurasi, impor melalui palet, lalu edit berkas dari luar. Periksa apakah profil baru dan perubahan berikutnya langsung berlaku tanpa memulai ulang aplikasi.
  - Jika gagal, buat direktori sebelum `reload::start` mendaftarkan pemantau dan muat ulang konfigurasi setelah impor berhasil. Jika lulus, catat hasil dan tutup temuan tanpa perubahan kode.

**Verifikasi fase 3.** Pada `ef92b83`, tes Settings lulus dua kali dan direktori uji terhapus. UTF-8, UTF-8 dengan BOM, UTF-16 LE/BE, urutan override, diagnostik include opsional dan prioritas warna lulus. Pada `a13ac30`, uji jendela dengan APPDATA dan LOCALAPPDATA terpisah memakai palet, server privat serta profil Windows Terminal sintetis. Sebelum perbaikan, profil baru dan perubahan eksternal tidak terbaca. Setelah perbaikan, impor langsung berlaku dan perubahan eksternal menambah profil kedua serta mengubah ukuran font ke 19. Tes permanen memeriksa watcher sejak penulisan pertama.

Total fase 2–3, 501 tes berbeda lulus (6 wire, 88 model dan sesi, 134 config, 268 integrasi klien, 5 unit klien). Dua tes COM diabaikan. Clippy workspace semua target lulus. Windows menolak penggantian `target/debug/bratan.exe` yang sedang digunakan (galat 5). Biner tes klien terbaru dijalankan satu per satu dari keluaran Cargo di target standar. Hasil rangkaian akhir ada di bagian verifikasi akhir.

## Fase 4 — Jaga fokus input dan ukuran panel

- [x] **[4. Find tersembunyi](docs/audit-bratan-0.6.10-lanjutan.md#4-find-masih-mengambil-input-setelah-panelnya-hilang-dari-tampilan)** — Tutup Find saat target keluar dari tampilan. Kirim `SearchCmd::Close` jika panel masih bisa dijangkau. Bersihkan status lokal saat koneksi berganti. Uji pindah tab atau workspace, tutup panel, zoom dan koneksi ulang. Tombol serta input IME harus masuk ke panel aktif tanpa mengubah kueri lama.
- [x] **[5. Ukuran minimum split bertingkat](docs/audit-bratan-0.6.10-lanjutan.md#5-split-bertingkat-bisa-menyisakan-panel-selebar-nol-piksel)** — Hitung minimum setiap cabang di `PaneNode` dari bawah ke atas. Jumlahkan kedua minimum dan celah pada sumbu split, ambil maksimum pada sumbu lain. Gunakan batas yang sama untuk panel dan pemisah.
  - Uji `((1, 2), 3)` pada lebar 120 px, rasio luar 0,1 dan celah 1 px. Tiap panel harus mendapat minimal 20 px. Uji sumbu vertikal, kombinasi sumbu, posisi pemisah dan ruang yang terlalu kecil tanpa ukuran negatif.

**Verifikasi fase 4.** Find ditutup saat pindah tab lokal maupun setelah snapshot. Klik Settings, perpindahan workspace, zoom, penghapusan panel, koneksi ulang, tombol dan teks IME diuji. Uji dua klien pipe memastikan pemilik baru tidak mewarisi sorotan lama. Lebar tiga panel pada contoh 120 px menjadi 20, 20 dan 78 px. Uji sumbu vertikal, sumbu campuran, batas drag dan ruang sempit lulus.

## Fase 5 — Selaraskan status agen dengan tampilan dan proses shell

- [x] **[6. Hasil agen di balik Settings](docs/audit-bratan-0.6.10-lanjutan.md#6-hasil-agen-dapat-dianggap-sudah-terlihat-di-balik-settings)** — Pisahkan langganan frame dari status terlihat di `WindowView` dan `Server::visible`. Saat Settings aktif di jendela depan, `TurnEnd` harus memicu `attention`, `unread` dan satu `Notify` tanpa mengubah ukuran terminal. Akui hasil saat panel terlihat kembali. Pertahankan `Ask` sampai dijawab.
- [x] **[7. Agen setelah restart shell](docs/audit-bratan-0.6.10-lanjutan.md#7-agen-yang-hanya-dikenali-dari-hook-tetap-bekerja-setelah-shell-dimulai-ulang)** — Bersihkan status agen proses lama di server dan model saat shell keluar. Atur ulang pelacakan `agent_proc` saat restart berhasil. Uji agen yang hanya dikenali lewat hook, agen hasil pemindaian dan restart gagal lalu berhasil. Setelah `exit 37`, shell baru harus bebas dari status `Working` lama dan dapat mendeteksi agen baru bernama sama.

**Verifikasi fase 5.** Protokol 12 menambahkan TerminalVisible. Settings mempertahankan langganan dan ukuran panel, termasuk setelah koneksi ulang. Uji pipe mencatat satu Notify untuk TurnEnd, mempertahankan Ask sampai ada input dan memastikan status lama hilang saat exit 37. Restart gagal lalu berhasil serta deteksi ulang agen bernama sama lulus. Total untuk fase 4–5, 24 tes protokol, 124 tes view dan empat tes sesi terarah lulus.

## Fase 6 — Ukur dan kurangi alokasi

Gunakan [pengukuran audit](docs/audit-bratan-0.6.10-lanjutan.md#optimisasi-berisiko-rendah) sebagai pembanding. Dua percobaan pertama mengurangi alokasi di kode uji. Untuk dua usulan terakhir, ukur dampak di fungsi pemanggil sebelum menerapkan perubahan.

- [x] **Penelusuran panel** — Kumpulkan ID di satu `Vec` dalam `PaneNode::leaves`. Cocokkan urutan pada pohon seimbang, miring dan campuran sumbu dengan 8, 32 dan 64 daun.
- [x] **Sidebar agen** — Gunakan satu hasil `agent_rows()` untuk posisi dan gambar di `App::render`. Uji prioritas, urutan, persegi panjang dan sasaran klik setelah perubahan status pada 1, 8 dan 32 agen.
- [x] **Penutupan panel** — Pinjam snapshot di `WindowView::mark_closing`. Ukur input Find, `ClosePane` dan `CloseTab`. Pastikan himpunan panel yang ditutup tetap sama dan tidak ada salinan penuh snapshot.
- [x] **Nilai awal konfigurasi** — Buat `Config::default()` di `keys::apply` hanya ketika dibutuhkan atau pakai bersama per pemuatan. Ukur 0, 1, 10 dan 100 entri serta konfigurasi nyata. Pertahankan hasil reset, keybind dan urutan include.

**Verifikasi fase 6.** Tes permanen untuk urutan daun, perubahan prioritas dan sasaran klik agen, himpunan panel yang ditutup, reset dan urutan include lulus dalam 18 tes model protokol, 126 tes view dan 46 tes parser. Logika penutupan pindah dari App ke WindowView::mark_closing agar bisa diuji langsung dengan snapshot pinjaman.

Jumlah panggilan alloc, alloc_zeroed dan realloc per operasi dalam profil debug, dengan satu thread tes. Kedua pengukuran memakai input yang sama. Untuk mark_closing, pesan sudah tersedia dan himpunan awal kosong. CloseTab menutup satu panel. Pengukuran ini tidak mengukur byte atau latensi.

| Operasi | Ukuran | Sebelum | Sesudah |
| --- | --- | --- | --- |
| leaves, pohon miring | 8 / 32 / 64 daun | 10 / 36 / 69 | 2 / 4 / 5 |
| Baris agen dan persegi panjang | 1 / 8 / 32 agen | 11 / 56 / 208 | 7 / 30 / 107 |
| mark_closing, Find | 1 / 8 / 32 agen | 12 / 54 / 198 | 0 / 0 / 0 |
| mark_closing, ClosePane | 1 / 8 / 32 agen | 13 / 55 / 199 | 1 / 1 / 1 |
| mark_closing, CloseTab | 1 / 8 / 32 agen | 14 / 56 / 200 | 2 / 2 / 2 |
| parse_str, font-size = 14 | 0 / 1 / 10 / 100 entri | 166 / 332 / 1.819 / 16.672 | 166 / 170 / 199 / 472 |
| parse_str, contoh README beserta tema | 7 entri | 4.748 | 212 |
| parse_str, konfigurasi uji UI fase 4 | 18 entri | 3.157 | 241 |

## Verifikasi akhir

Pada 30 Desember 2026, dua proses pengguna masih memakai `target/debug/bratan.exe` saat pemeriksaan pertama. Windows menolak penggantian berkas dengan galat 5. Setelah berkas bebas, Cargo berhasil menggantinya. Skrip asli `.\scripts\test.ps1 Functional` dan `.\scripts\test.ps1 Performance` dijalankan berurutan di target debug standar dengan dua job build, satu thread tes dan `CI` tidak disetel.

- **Fungsional** — 843 lulus, 0 gagal, 7 diabaikan (5 WSL dan 2 COM). Sebanyak 414 tes lulus di luar klien, 5 tes unit dan 424 tes integrasi lulus di klien. Hasil skrip asli sama dengan verifikasi sebelumnya yang memakai target example sementara untuk 28 modul integrasi klien.
- **Perbaikan fixture** — Pada pengujian pertama, live_notifications_do_not_rewrite_the_layout mengirim Ask setelah shell keluar. Server kini mengabaikan hook terlambat. Uji mempertahankan bel pada panel lama dan mengirim Ask ke shell aktif pada split kedua. Pada pengulangan seluruh tes di luar klien, isi layout dan waktu modifikasinya tetap sama. Tes hook dan Shift+Enter juga lulus.
- **Performa** — Keempat tes lulus bersama pada dua percobaan terakhir dari 11 kali menjalankan skrip asli. Sembilan percobaan pertama melewati sedikitnya satu batas waktu. Latensi masih bervariasi. Pada verifikasi terpisah saat berkas masih terkunci, keempat tes juga lulus dengan p99 input 501,1 µs, pencarian 347,5 µs dan pipe 1,6395 ms serta median UI 669 µs untuk 27 frame.
- **Pemeriksaan statis** — cargo clippy --offline --locked --workspace --all-targets -- -D warnings dan git diff --check lulus.

### Pengulangan skrip Performance

Semua waktu dalam milidetik. Batas lokal untuk median UI adalah di bawah 1 ms. Untuk input biasa maupun dengan pencarian, p99 harus di bawah 2 ms dan maksimum di bawah 5 ms. Untuk pipe, p99 harus di bawah 3 ms dan maksimum di bawah 10 ms.

| Percobaan | Median UI | P99 input | P99 pencarian | P99 pipe | Maks. pipe | Tes yang gagal |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| 1 | 2,284 | 0,3326 | 4,0806 | 5,5496 | 18,0006 | UI, pencarian, pipe |
| 2 | 8,845 | 0,2618 | 0,4583 | 3,9531 | 4,5093 | UI, pipe |
| 3 | 0,496 | 0,2812 | 0,2997 | 13,2248 | 22,4567 | pipe |
| 4 | 2,747 | 0,0717 | 0,1522 | 2,0771 | 2,1888 | UI |
| 5 | 2,094 | 0,4031 | 0,3435 | 45,0529 | 65,6967 | UI, pipe |
| 6 | 1,569 | 0,3251 | 0,3147 | 4,0810 | 5,2583 | UI, pipe |
| 7 | 1,182 | 0,4711 | 0,4370 | 31,6798 | 34,2346 | UI, input, pipe |
| 8 | 0,468 | 0,3444 | 0,0994 | 6,9225 | 7,9938 | pipe |
| 9 | 2,807 | 1,6113 | 6,4768 | 18,5623 | 24,0571 | UI, pencarian, pipe |
| 10 | 0,463 | 0,3880 | 0,2410 | 0,6928 | 1,0544 | Tidak ada |
| 11 | 0,459 | 0,5789 | 0,3558 | 0,8185 | 1,0142 | Tidak ada |

Maksimum input melewati batas pada percobaan 7 (6,5361 ms). Maksimum pencarian melewati batas pada percobaan 1 (7,4798 ms) dan 9 (6,8764 ms). Proses kompilasi Rust lain aktif selama beberapa percobaan. Pada percobaan 7, dari 34,2346 ms perjalanan terlama lewat pipe, hanya 0,0841 ms dihabiskan di dalam panel. Pengukuran terpisah dengan membaca `Stopwatch` berulang kali selama lima detik di luar Bratan mencatat lima jeda di atas 3 ms, dengan maksimum 6,1783 ms. Data ini belum cukup untuk memastikan penyebab variasi latensi.
