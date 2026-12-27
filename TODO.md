# Perbaikan GUI dan performa Wraith

Evaluasi ulang [temuan GUI dan performa](docs/found.md). Entri yang sudah dicentang merujuk pada audit GUI 28 Desember 2026. Lokasi kode klien relatif terhadap `crates/client/src/`. Angka alokasi berasal dari uji terisolasi pada build debug Windows dan mencakup realokasi. Tampilan multi-monitor belum diuji langsung.

## P1 — Rendering dan kontrol

- [x] **Gambar ulang setelah reset atlas** — Saat generasi atlas berubah, `app.rs:2196` langsung menggambar ulang satu kali dengan slot DXGI yang sama. Slot dipakai saat `Present` dipanggil. Uji atlas 32×32 pada swap chain HWND dan DirectComposition mencatat tepat satu `Present` setelah reset tanpa menunggu resize atau input baru, baik dari `idle` maupun jalur render blocking.
- [x] **#1 Warna emoji COLR** — `atlas.rs:259` menghasilkan RGBA premultiplied, tetapi `shaders.hlsl:163` membuang RGB untuk kind 2. Kembalikan `t * i.color.a` khusus glyph warna. Uji emoji multicolor dan teks mono berdampingan pada dua tingkat opacity.
- [x] **#4 Dropdown Settings** — `settings.rs:686` hanya memakai ruang bawah. Hitung kapasitas kedua sisi, buka ke atas bila perlu, dan hitung offset dari jumlah baris aktual. Tangani kapasitas nol. Uji pilihan terakhir, navigasi keyboard dan klik pada baris terbawah.
- [x] **#2 Batas maximized** — `window.rs:350` hanya mengoreksi sisi atas. Bandingkan batas client dalam koordinat layar dengan work area monitor. Jika melampaui batas, koreksi sisi terkait dengan metrik frame per DPI tanpa inset ganda. Uji maximize/restore pada 100% dan 150%, dua monitor dan posisi taskbar berbeda.

## P2 — Kasus bersyarat dan penggunaan memori

- [x] **Glyph hilang setelah atlas penuh** — Atlas menyimpan glyph kosong yang sah. Glyph yang gagal dimuat karena kapasitas dapat dicoba lagi pada frame berikutnya. Uji atlas 64×64 memverifikasi pemulihan glyph dan generasi atlas yang tetap stabil pada redraw berikutnya.
- [x] **Gunakan ulang buffer quad di jalur utama** — Buffer quad tanpa tekstur dikembalikan setelah submit atau saat frame dibatalkan untuk membangun ulang UV atlas. Uji offscreen memverifikasi penggunaan ulang buffer, resize, dua pane, gambar dan urutan overlay.
- [x] **Batasi kapasitas awal `StyleRun`** — Baris kotor pertama dimulai dengan paling banyak empat slot. Jumlah run aktual menjadi kapasitas awal untuk baris kotor berikutnya, dengan batas bawah empat slot atau lebar terminal jika lebih sempit.
- [x] **Hapus alokasi yang tidak terpakai pada `previous`** — `previous` dimulai dengan `Vec::new()` dan menerima pemindahan cache baris saat ukuran dan warna masih cocok. Uji mencakup dua frame penuh identik, perubahan palet dan resize.
- [x] **#3 Urutan ikon** — `app.rs:4060` mengirim ikon setelah chrome, kecuali popup tab yang sudah digambar terakhir. Pisahkan batch ikon per lapisan sebelum overlay berikutnya. Uji tumpang tindih ikon dengan toast, tooltip dan palette pada jendela kecil; pertahankan popup tab di atas ikon.
- [x] **#5 Tooltip** — `app.rs:3993` hanya membatasi posisi horizontal. Balik ke atas bila ruang bawah kurang, lalu batasi posisi vertikal termasuk border. Uji warning Settings pada baris terakhir dan jendela pendek.
- [x] **Cegah pemakaian UV lama** — `app.rs:2411–2413,4231–4239` memeriksa generasi atlas sebelum mengirim frame. Saat generasi berubah, aplikasi membatalkan frame dan meminta satu kali gambar ulang. Pemulihan token dan glyph yang gagal dimuat dicatat terpisah di P1 dan P2.
- [x] **Font feature** — `font.rs:150` membocorkan nama fitur kustom per pembuatan FontStack. Pinjam nama sampai konversi ke tag DirectWrite selesai. Uji override fitur berulang dan pantau alokasi saat zoom/reload berulang.

Pembandingan dengan reservasi satu slot per kolom memakai frame 200×60 dan delta satu baris. Median diambil dari 31 sampel per skenario pada build Windows teroptimisasi. Hasil serialisasi Postcard identik pada semua skenario.

| Frame | Panggilan alokasi | Byte yang diminta | Kapasitas `StyleRun` (byte) | Median (µs) |
| --- | ---: | ---: | ---: | ---: |
| Penuh, polos | 483 → 483 | 512.992 → 42.592 | 480.000 → 9.600 | 2.393 → 2.487 |
| Penuh, gaya bergantian | 12.063 → 12.069 | 494.692 → 507.012 | 480.000 → 482.240 | 5.371 → 5.059 |
| Delta, polos | 10 → 10 | 8.637 → 797 | 8.000 → 160 | 42,6 → 43,6 |
| Delta, gaya bergantian | 203 → 209 | 8.332 → 20.652 | 8.000 → 10.240 | 89,0 → 91,9 |

## P3 — Pengukuran performa dan pemeliharaan

- [ ] **Sesuaikan kapasitas target Settings** — `settings.rs:687,720–793` menyediakan 26 slot pada halaman Appearance 900×600 dengan sel 9×18. Halaman ini memerlukan 33 target, atau 43 saat daftar tema menampilkan 10 pilihan. Hitung juga kontrol tambahan, tombol reset, isi daftar dan footer. Uji alokasi serta klik pilihan terakhir saat daftar terbuka ke atas dan ke bawah.
- [ ] **Ukur `clone` dan `mem::take` untuk teks run** — Di `crates/server/src/frame_build.rs:65–75`, uji `take` hanya saat membuat run baru. Pada frame 200×60 polos, jumlah alokasi turun dari 483 ke 424. Saat gaya berganti tiap sel, total byte yang diminta naik dari 494.692 ke 578.684. Ukur waktu pada build release dan periksa kesamaan `FrameDelta` untuk sel kosong, karakter lebar dan grafem gabungan sebelum memilih.
- [ ] **Ukur salinan snapshot per klien** — `crates/server/src/model.rs:66–72` menyalin model, lalu `crates/server/src/session.rs:402–413` menyalin snapshot untuk setiap penerima GUI atau watch. Satu salinan dengan 10 tab dalam satu workspace membutuhkan 25 alokasi. Bandingkan 0, 1 dan beberapa penerima. Uji pemindahan snapshot asli ke penerima terakhir sambil menjaga urutan pesan dan format protokol.
- [x] **Filtering gambar** — `grid.rs:290` memakai point sampling bersama. Sampler linear khusus batch gambar kini dipakai untuk ikon PNG dan Kitty, sementara glyph tetap memakai point sampling.
- [x] **Jalur gambar tak terpakai** — helper `arc`/tab dan cabang shader kind 6–9 masih dipakai oleh pengujian paint, jadi dipertahankan. Tes paint dan grid berhasil.

## Bukan regresi

Border abu-abu tetap di `app.rs:4053` sesuai permintaan desain. Tidak perlu menggantinya dengan warna divider tema.
