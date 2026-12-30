# Bratan 0.6.10 — rencana perbaikan audit lanjutan

Mulai dari **fase 1** untuk mencegah hilangnya sesi. Semua pekerjaan [audit sebelumnya](docs/audit-bratan-0.6.10.md) sudah selesai. Hasil verifikasinya tersimpan di `TODO.md` pada commit `b1d4668`.

Pada `28a7d64`, 12 skenario [audit lanjutan](docs/audit-bratan-0.6.10-lanjutan.md) mengonfirmasi **10 temuan**. Nomor 2 dan 4 masing-masing memiliki dua skenario. Nomor 11 masih perlu uji desktop. Kegagalan pembersihan tes Settings dan empat usulan optimisasi dihitung terpisah.

## Fase 1 — Lindungi layout dan riwayat saat pemulihan

- [ ] **[1. Layout gagal dibaca](docs/audit-bratan-0.6.10-lanjutan.md#1-gagal-membaca-layout-dapat-menghapus-sesi-yang-valid)** — Di `session::load_model`, bedakan berkas yang belum ada, layout valid, galat I/O dan data rusak. Coba baca ulang saat terkunci. Karantina layout rusak bersama riwayatnya. Jika pembacaan atau karantina gagal, blokir pembersihan snapshot serta penulisan layout dan riwayat di lokasi asal, termasuk saat simpan otomatis dan saat server berhenti.
  - Uji kunci Windows `share_mode(0)` yang dilepas sebelum dan sesudah server berhenti. Saat dibuka kembali, panel 1 dan isi `1.snap` harus pulih. Uji juga karantina yang gagal dan pembersihan snapshot usang setelah layout berhasil dimuat.
- [ ] **[9. Tab aktif tidak valid](docs/audit-bratan-0.6.10-lanjutan.md#9-layout-dengan-tab-aktif-yang-tidak-ada-lolos-validasi)** — Di `Model::from_json`, periksa keanggotaan `active_tab` dalam workspace. Catat peringatan dan pilih tab pertama jika referensi hilang atau milik workspace lain. Gunakan `None` untuk workspace kosong.
  - Dengan daftar `[1]` dan tab aktif 99, uji bahwa tab 1 beserta panelnya pulih dan bertahan setelah simpan ulang. Sesuaikan asersi uji lokal yang saat ini mengharapkan seluruh layout ditolak.

## Fase 2 — Pertahankan pilihan workspace dan profil pengguna

- [ ] **[2. Pembuatan workspace](docs/audit-bratan-0.6.10-lanjutan.md#2-membuat-workspace-dapat-merebut-workspace-jendela-lain)** — Ganti `awaiting_new_ws` dengan balasan server yang mengaitkan ID workspace baru dengan permintaan pembuat. Pilih workspace untuk aksi pengguna, termasuk lewat palet. Pembuatan otomatis dari konfigurasi harus mempertahankan pilihan jendela.
  - Uji kedua urutan kedatangan snapshot lewat dua klien pipe. Bila B mendapat 2 dan A membuat 3, A harus membuka 3 dan B tetap di 2 tanpa `WorkspaceTaken`. Uji juga permintaan gagal dan koneksi ulang.
- [ ] **[3. Impor profil Windows Terminal](docs/audit-bratan-0.6.10-lanjutan.md#3-impor-windows-terminal-mengalahkan-profil-dari-include-relatif)** — Teruskan jalur konfigurasi sebenarnya dari `wt::import` ke `plan_import` dalam transaksi `edit::write`. Laporkan kegagalan include wajib dan batalkan impor sebelum menulis perubahan.
  - Jalankan impor dari direktori lain. Pastikan hanya `Extra` yang ditambahkan, `Work` tetap menjadi profil default dengan perintah `mine.exe` dan isi include tetap sama. Impor kedua harus menambahkan nol profil.

## Fase 3 — Perbaiki konfigurasi dan tes Settings

- [ ] **[Pembersihan tes Settings](docs/audit-bratan-0.6.10-lanjutan.md#verifikasi)** — Di `crates/client/tests/settings.rs`, bersihkan `config.bratan.lock` milik tes setelah semua penulis selesai. Pertahankan kunci aplikasi di `edit::lock_writer`. Ulangi tes `paste_warning_mouse_and_keyboard_edits_survive_reopening_the_config` dua kali. Kedua nilai harus terbaca benar dan direktori uji terhapus tanpa galat 145.
- [ ] **[10. Encoding include](docs/audit-bratan-0.6.10-lanjutan.md#10-file-utf-16-yang-bekerja-sebagai-config-utama-gagal-sebagai-include)** — Untuk konsistensi, gunakan `decode` yang sama untuk konfigurasi utama dan include. Abaikan hanya `NotFound` untuk include opsional. Laporkan sumber galat lain. Uji UTF-8 dan UTF-16 LE/BE dengan BOM, urutan override serta impor fase 2. Nilai `font-size = 19` harus sama melalui kedua jalur.
- [ ] **[8. Prioritas warna](docs/audit-bratan-0.6.10-lanjutan.md#8-mengatur-ulang-satu-warna-dapat-menonaktifkan-warna-eksplisit-lainnya)** — Lacak tema, foreground, background dan palet secara terpisah di parser. Hitung `colors_set` dari pengaturan yang masih aktif. Dengan kedua urutan `foreground = #112233` dan `background =` kosong, warna eksplisit tetap menang atas skema Windows Terminal. Uji dengan tema, tanpa tema dan setelah semua warna direset.
- [ ] **[11. Verifikasi hot reload pada instalasi baru](docs/audit-bratan-0.6.10-lanjutan.md#11-pemantauan-config-dapat-terlewat-pada-instalasi-baru)** — Gunakan profil tanpa konfigurasi lama dengan `APPDATA` dan `LOCALAPPDATA` berbeda. Mulai tanpa direktori konfigurasi, impor melalui palet, lalu edit berkas dari luar. Periksa apakah profil baru dan perubahan berikutnya langsung berlaku tanpa memulai ulang aplikasi.
  - Jika gagal, buat direktori sebelum `reload::start` mendaftarkan pemantau dan muat ulang konfigurasi setelah impor berhasil. Jika lulus, catat hasil dan tutup temuan tanpa perubahan kode.

## Fase 4 — Jaga fokus input dan ukuran panel

- [ ] **[4. Find tersembunyi](docs/audit-bratan-0.6.10-lanjutan.md#4-find-masih-mengambil-input-setelah-panelnya-hilang-dari-tampilan)** — Tutup Find saat target keluar dari tampilan. Kirim `SearchCmd::Close` jika panel masih bisa dijangkau. Bersihkan status lokal saat koneksi berganti. Uji pindah tab atau workspace, tutup panel, zoom dan koneksi ulang. Tombol serta input IME harus masuk ke panel aktif tanpa mengubah kueri lama.
- [ ] **[5. Ukuran minimum split bertingkat](docs/audit-bratan-0.6.10-lanjutan.md#5-split-bertingkat-bisa-menyisakan-panel-selebar-nol-piksel)** — Hitung minimum setiap cabang di `PaneNode` dari bawah ke atas. Jumlahkan kedua minimum dan celah pada sumbu split, ambil maksimum pada sumbu lain. Gunakan batas yang sama untuk panel dan pemisah.
  - Uji `((1, 2), 3)` pada lebar 120 px, rasio luar 0,1 dan celah 1 px. Tiap panel harus mendapat minimal 20 px. Uji sumbu vertikal, kombinasi sumbu, posisi pemisah dan ruang yang terlalu kecil tanpa ukuran negatif.

## Fase 5 — Selaraskan status agen dengan tampilan dan proses shell

- [ ] **[6. Hasil agen di balik Settings](docs/audit-bratan-0.6.10-lanjutan.md#6-hasil-agen-dapat-dianggap-sudah-terlihat-di-balik-settings)** — Pisahkan langganan frame dari status terlihat di `WindowView` dan `Server::visible`. Saat Settings aktif di jendela depan, `TurnEnd` harus memicu `attention`, `unread` dan satu `Notify` tanpa mengubah ukuran terminal. Akui hasil saat panel terlihat kembali. Pertahankan `Ask` sampai dijawab.
- [ ] **[7. Agen setelah restart shell](docs/audit-bratan-0.6.10-lanjutan.md#7-agen-yang-hanya-dikenali-dari-hook-tetap-bekerja-setelah-shell-dimulai-ulang)** — Bersihkan status agen proses lama di server dan model saat shell keluar. Atur ulang pelacakan `agent_proc` saat restart berhasil. Uji agen yang hanya dikenali lewat hook, agen hasil pemindaian dan restart gagal lalu berhasil. Setelah `exit 37`, shell baru harus bebas dari status `Working` lama dan dapat mendeteksi agen baru bernama sama.

## Fase 6 — Ukur dan kurangi alokasi

Gunakan [pengukuran audit](docs/audit-bratan-0.6.10-lanjutan.md#optimisasi-berisiko-rendah) sebagai pembanding. Dua percobaan pertama mengurangi alokasi di kode uji. Untuk dua usulan terakhir, ukur dampak di fungsi pemanggil sebelum menerapkan perubahan.

- [ ] **Penelusuran panel** — Kumpulkan ID di satu `Vec` dalam `PaneNode::leaves`. Cocokkan urutan pada pohon seimbang, miring dan campuran sumbu dengan 8, 32 dan 64 daun.
- [ ] **Sidebar agen** — Gunakan satu hasil `agent_rows()` untuk posisi dan gambar di `App::render`. Uji prioritas, urutan, persegi panjang dan sasaran klik setelah perubahan status pada 1, 8 dan 32 agen.
- [ ] **Penutupan panel** — Pinjam snapshot di `App::mark_closing`. Ukur input Find, `ClosePane` dan `CloseTab`. Pastikan himpunan panel yang ditutup tetap sama dan tidak ada salinan penuh snapshot.
- [ ] **Nilai awal konfigurasi** — Buat `Config::default()` di `keys::apply` hanya ketika dibutuhkan atau pakai bersama per pemuatan. Ukur 0, 1, 10 dan 100 entri serta konfigurasi nyata. Pertahankan hasil reset, keybind dan urutan include.

## Verifikasi tiap fase

Tambahkan tes regresi permanen untuk setiap perbaikan. Centang butir setelah pengujian lulus. Gunakan [rangkaian tes proyek](README.md#choosing-a-test-suite) secara berurutan di `target/` standar dengan profil debug. Jika format pesan berubah, uji pertukaran pesan dan sesuaikan `PROTO_VERSION` bila perubahan tidak kompatibel.

Sebelum menutup pekerjaan, jalankan `.\scripts\test.ps1 Functional`, lalu `.\scripts\test.ps1 Performance`. Bandingkan jumlah alokasi sebelum dan sesudah optimisasi dengan beban yang sama. Catat terpisah kegagalan hook, Shift+Enter atau latensi UI yang muncul sesekali. Audit belum membuktikan regresi pada ketiganya.
