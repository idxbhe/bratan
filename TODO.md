# Bratan — rencana pengembangan antarmuka

## Fase 1 — Menu konteks tab

- [ ] Tambahkan **Duplicate Tab** ke menu klik kanan tab terminal. Buka sesi baru dengan profil dan direktori kerja tab sumber jika tersedia.
- [ ] Tambahkan **Split Tab** ke menu yang sama. Gunakan mekanisme split yang sudah ada untuk membuat panel baru di tab tersebut.
- [ ] Uji klik kanan pada tab aktif dan tab lain. Pastikan tindakan berlaku pada tab yang diklik, opsi terminal tidak muncul di tab Settings, dan Rename serta Close tetap berfungsi.

## Fase 2 — Lebar dan pengguliran tab

- [ ] Tetapkan lebar minimum tab agar judul dan tombol tutup tetap terbaca saat banyak tab terbuka. Sesuaikan dengan skala layar dan batas lebar dari konfigurasi.
- [ ] Aktifkan pengguliran horizontal saat tab tidak lagi muat. Dukung roda tetikus dan tampilkan tab aktif secara otomatis saat pengguna membuka atau berpindah tab.
- [ ] Uji saat jendela dipersempit, diperlebar, dan setelah tab ditutup. Pastikan klik, menu konteks, dan tombol tutup tetap mengenai tab yang tepat setelah digulir.

## Fase 3 — Tata letak dan kontrol Settings

- [ ] Sembunyikan sidebar utama saat tab Settings aktif. Pulihkan kondisi sidebar sebelumnya ketika pengguna kembali ke tab terminal.
- [ ] Perlebar navigasi samping di dalam Settings agar label kategori terbaca. Pastikan area konten tetap dapat digunakan pada jendela sempit.
- [ ] Tambahkan jarak antara indikator pilihan dan isi item yang dipilih. Pertahankan perataan label saat pilihan berubah.
- [ ] Tambahkan tombol panah kiri dan kanan pada kontrol **On/Off**. Kedua tombol mengubah nilai dan tetap mendukung navigasi keyboard.
- [ ] Uji perpindahan tab, kategori, dan nilai On/Off dengan tetikus serta keyboard pada beberapa skala layar.

## Fase 4 — Pengaturan dan dialog Paste Warning

- [ ] Tambahkan **Paste Warning** ke Settings memakai kontrol On/Off dari fase 3. Gunakan On sebagai nilai awal agar perilaku konfigurasi lama tetap sama. Simpan pilihan setelah aplikasi ditutup.
- [ ] Saat On, pertahankan kondisi pemicu konfirmasi yang sudah ada. Saat Off, teruskan paste tanpa dialog.
- [ ] Ganti dialog bawaan Windows dengan dialog yang mengikuti tema, tipografi, dan gaya tombol Bratan. Tampilkan jumlah baris, pratinjau teks, serta tombol **Paste** dan **Cancel**.
- [ ] Uji kedua nilai setelah aplikasi dibuka ulang. Pastikan Paste mengirim teks lengkap tepat sekali ke panel asal, sedangkan Cancel, Esc, dan menutup dialog tidak mengirim teks apa pun.
