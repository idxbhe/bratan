# Bratan — rencana pengembangan antarmuka

## Fase 0 — Audit dan optimasi pengujian

- [x] Periksa tes usang dan duplikasi di seluruh workspace. Dari 780 tes Rust, tidak ada isi tes yang identik setelah normalisasi spasi. Dua tes input saat output padat kini berbagi fungsi pengukuran dan tetap menguji kondisi dengan dan tanpa pencarian.
- [x] Pisahkan pengujian fungsional dari empat pengukuran latensi untuk pengembangan lokal melalui mode `Functional` dan `Performance`.
- [x] Sediakan [perintah pengujian](README.md#choosing-a-test-suite) melalui `scripts/test.ps1` dengan mode `Quick`, `Tabs`, `Settings`, dan `Paste`.
- [x] Cocokkan daftar tes `Functional` dan `Performance` dengan `Full`. Seluruh 780 tes tercakup tanpa tumpang tindih, termasuk tujuh tes khusus WSL dan COM yang dilewati secara bawaan. CI dan alur rilis tetap menjalankan seluruh workspace.

Catatan verifikasi Fase 0 — Keempat tes latensi lulus saat dijalankan terpisah. Pada pengulangan `Full`, `remote_input_round_trip_is_fast` mencatat p99 sebesar 3,36 ms, melewati batas 3 ms. Ambang tetap dipertahankan.

## Fase 1 — Menu konteks tab

- [x] Tambahkan **Duplicate Tab** ke menu klik kanan tab terminal. Buka sesi baru dengan profil dan direktori kerja tab sumber jika tersedia.
- [x] Tambahkan **Split Tab** ke menu yang sama. Gunakan mekanisme split yang sudah ada untuk membuat panel baru di tab tersebut.
- [x] Uji klik kanan pada tab aktif dan tab lain. Pastikan tindakan berlaku pada tab yang diklik, opsi terminal tidak muncul di tab Settings, dan Rename serta Close tetap berfungsi.

Catatan verifikasi Fase 1 — Seluruh 203 tes dalam rangkaian `Tabs` lulus saat keenam biner tes dijalankan berurutan. Uji klik kanan di Windows juga lulus untuk tab aktif, tab lain, dan Settings. Pada tab dengan beberapa panel, Duplicate dan Split mengikuti panel yang terakhir fokus di tab tersebut.

## Fase 2 — Lebar dan pengguliran tab

- [x] Tetapkan lebar minimum tab agar judul dan tombol tutup tetap terbaca saat banyak tab terbuka. Sesuaikan dengan skala layar dan batas lebar dari konfigurasi.
- [x] Aktifkan pengguliran horizontal saat tab tidak lagi muat. Dukung roda tetikus dan tampilkan tab aktif secara otomatis saat pengguna membuka atau berpindah tab.
- [x] Perbarui ekspektasi tab padat di `crates/client/tests/chrome.rs` dan `crates/client/tests/view.rs` saat pengguliran tersedia. Uji lebar minimum dan akses ke tab di luar layar.
- [x] Uji saat jendela dipersempit, diperlebar, dan setelah tab ditutup. Pastikan klik, menu konteks, dan tombol tutup tetap mengenai tab yang tepat setelah digulir.

Catatan verifikasi Fase 2 — Uji Windows dengan lima tab lulus pada lebar 1.000 dan 476 piksel. Roda vertikal dan horizontal, pemilihan tab, Rename, dan tombol tutup mengenai tab yang diharapkan setelah pengguliran.

## Fase 3 — Tata letak dan kontrol Settings

- [x] Sembunyikan sidebar utama saat tab Settings aktif. Pulihkan kondisi sidebar sebelumnya ketika pengguna kembali ke tab terminal.
- [x] Perlebar navigasi samping di dalam Settings agar label kategori terbaca. Pastikan area konten tetap dapat digunakan pada jendela sempit.
- [x] Tambahkan jarak antara indikator pilihan dan isi item yang dipilih. Pertahankan perataan label saat pilihan berubah.
- [x] Tambahkan tombol panah kiri dan kanan pada kontrol **On/Off**. Kedua tombol mengubah nilai dan tetap mendukung navigasi keyboard.
- [x] Uji perpindahan tab, kategori, dan nilai On/Off dengan tetikus serta keyboard pada beberapa skala layar.

Catatan verifikasi Fase 3 — Seluruh 210 tes dalam rangkaian `Settings` lulus saat kelima biner tes dijalankan berurutan. Tes tata letak dan interaksi mencakup skala 100%, 125%, 150%, dan 200%. Uji Windows pada skala 100% dengan lebar 1.000 dan 476 piksel memeriksa navigasi, perubahan nilai melalui tetikus dan keyboard, serta pemulihan sidebar.

## Fase 4 — Pengaturan dan dialog Paste Warning

- [x] Tambahkan **Paste Warning** ke Settings memakai kontrol On/Off dari fase 3. Gunakan On sebagai nilai awal agar perilaku konfigurasi lama tetap sama. Simpan pilihan setelah aplikasi ditutup.
- [x] Saat On, pertahankan kondisi pemicu konfirmasi yang sudah ada. Saat Off, teruskan paste tanpa dialog.
- [x] Ganti dialog bawaan Windows dengan dialog yang mengikuti tema, tipografi, dan gaya tombol Bratan. Tampilkan jumlah baris, pratinjau teks, serta tombol **Paste** dan **Cancel**.
- [x] Uji kedua nilai setelah aplikasi dibuka ulang. Pastikan Paste mengirim teks lengkap tepat sekali ke panel asal, sedangkan Cancel, Esc, dan menutup dialog tidak mengirim teks apa pun.

Catatan verifikasi Fase 4 — Seluruh 327 tes unik dari rangkaian `Paste`, `Settings`, dan `Tabs` lulus saat biner tes dijalankan berurutan. Uji Windows mencakup tiga peluncuran aplikasi, dua panel, teks melebihi panjang pratinjau, pengulangan Enter, serta pembatalan melalui Cancel, Esc, tombol ×, dan penutupan jendela.
