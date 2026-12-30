# Latensi input Bratan 0.6.10 — rincian fase 6

## Pengukuran

Setiap percobaan memakai 50 perintah `Text("x")`, satu perintah aktif, jeda 20 ms dan pemanasan 500 ms. Tes [remote_input_round_trip_is_fast](../crates/server/tests/session.rs) mengukur dari sebelum pengiriman hingga `pump_until` menerima `InputWritten`. Urutan ke-49 dan ke-50 setelah pengurutan menjadi P99 dan maksimum sesuai tes asli. Ambang lokal tetap P99 < 3 ms dan maksimum < 10 ms. Variabel `CI` tidak disetel.

Penanda waktu sementara mengikuti satu permintaan dari klien tes hingga kembali ke thread pemanggil. Semua thread berbagi jam monoton dalam satu proses. Pencetakan dilakukan setelah pengambilan sampel. Kondisi diam memakai `cmd.exe /d /q /k`, kondisi padat memakai `emit-seq flood`. CPU adalah rata-rata empat prosesor logis selama tiap perintah Cargo setelah kompilasi awal. Beban proses lain berubah sepanjang pengujian.

## Letak keterlambatan

Setiap kolom waktu berikut mengukur selang antara dua tahap berurutan dalam mikrodetik. Tiap baris memakai sampel maksimum dari satu percobaan. Waktu penerus dimulai setelah penulisan PTY. Waktu antre server dimulai ketika penerus mengambil event dan berakhir ketika server menerima `Ev::Pane`. Waktu klien dimulai setelah pembaca pipe mengurai balasan dan berakhir ketika `Client::next` mengambilnya.

| Sampel | Sampai antre panel | Panel hingga PTY | Penerus | Antre server | Hingga `forward_event` | Pilih penerima | Antre penulis | Pipe keluar | Antre klien | Hingga tes kembali |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Awal 2 padat | 1766,4 | 63,1 | 1546,1 | 20560,0 | 15,9 | 27,9 | 14424,9 | 85,0 | 30562,9 | 87,3 |
| Awal 3 padat | 107,7 | 174,4 | 13,8 | 35682,1 | 8,6 | 15,7 | 17,9 | 83,0 | 272,1 | 54,2 |
| Pembanding lama 2 diam | 92,1 | 102,2 | 41,2 | 24841,0 | 7,4 | 12,8 | 16,7 | 66,7 | 152,2 | 18,3 |
| Pembanding baru 2 padat | 93,7 | 63,0 | 30,6 | 16,8 | 4,9 | 8,7 | 22,2 | 39,7 | 1768,8 | 36,0 |

Pada pembanding lama 2 diam, server kembali menunggu pada 100,2 µs dan penerus selesai mengirim pada 236,6 µs. Server baru mengambil balasan pada 25076,5 µs. Pada pembanding baru 2 padat, pembaca selesai mengantrekan balasan pada 1963,0 µs dan klien selesai memproses frame sebelumnya pada 2034,1 µs. Jadi kolom antrean juga dapat mencakup pekerjaan lain atau waktu menunggu penjadwalan thread.

## Hasil tiap percobaan

Angka **tebal** menandai kegagalan. Tiap pasangan menunjukkan P99 / maksimum dalam milidetik. Semua tes dijalankan satu per satu. Baris dikelompokkan menurut konfigurasi.

| Konfigurasi dan nomor | CPU diam | Diam (ms) | CPU padat | Padat (ms) |
| --- | ---: | ---: | ---: | ---: |
| Awal 1 | 94,5% | 2,3654 / 3,6674 | 100,0% | **17,1488 / 27,2933** |
| Awal 2 | 93,6% | **2,5123 / 10,6393** | 98,4% | **30,1933 / 69,1395** |
| Awal 3 | 78,7% | 0,7983 / 0,8391 | 99,7% | **23,2196 / 36,4295** |
| Awal dengan penanda tambahan 1 | 60,6% | 0,6765 / 0,8687 | 87,3% | 0,7474 / 1,3806 |
| Awal dengan penanda tambahan 2 | 67,0% | 0,9862 / 1,6293 | 89,2% | 0,8630 / 1,0772 |
| Awal dengan penanda tambahan 3 | 57,1% | 0,6922 / 0,7041 | 90,3% | 0,8882 / 2,6899 |
| Langsung 1 | 84,4% | **4,8981 / 12,5762** | 87,6% | **4,4805 / 22,2119** |
| Langsung 2 | 58,8% | 1,8439 / 3,8032 | 95,5% | 2,1117 / 2,2964 |
| Langsung 3 | 58,0% | 1,3952 / 2,1740 | 92,1% | 0,8974 / 1,8980 |
| Langsung + MPSC di server 1 | 78,3% | **42,5587 / 46,8924** | 88,4% | **62,4031 / 62,5856** |
| Langsung + MPSC di server 2 | 100,0% | **33,2271 / 47,4356** | 100,0% | **35,2435 / 36,4525** |
| Langsung + MPSC di server 3 | 100,0% | **30,5368 / 33,5964** | 100,0% | **93,7001 / 93,7498** |
| Langsung + MPSC dan Select 1 | 32,8% | **3,9361 / 8,6007** | 68,3% | 0,5599 / 0,8303 |
| Langsung + MPSC dan Select 2 | 7,4% | 0,3980 / 0,4222 | 61,6% | 0,6432 / 1,2084 |
| Langsung + MPSC dan Select 3 | 7,9% | 0,7950 / 0,9152 | 64,8% | 0,6012 / 1,1634 |
| Penerus + MPSC dan Select 1 | 20,2% | 0,8306 / 0,8886 | 57,4% | 1,8158 / 1,8512 |
| Penerus + MPSC dan Select 2 | 16,7% | 0,7082 / 0,7638 | 63,4% | 1,8569 / 2,1509 |
| Penerus + MPSC dan Select 3 | 17,5% | 1,3006 / 1,4339 | 57,0% | 2,8204 / 2,8328 |
| Pembanding lama 1 | 44,9% | 0,9991 / 2,4547 | 62,7% | 0,4623 / 0,4989 |
| Pembanding lama 2 | 15,7% | **1,3937 / 25,3506** | 65,7% | 0,7055 / 0,7710 |
| Pembanding lama 3 | 10,5% | 0,4875 / 0,6103 | 64,8% | 1,1823 / 1,3684 |
| Pembanding baru 1 | 10,1% | 0,5046 / 0,6576 | 47,1% | 0,5351 / 0,5590 |
| Pembanding baru 2 | 29,8% | 0,5706 / 0,6021 | 63,2% | 0,7298 / 2,0844 |
| Pembanding baru 3 | 14,4% | 0,5339 / 0,6917 | 62,6% | 0,6756 / 0,8264 |

- **Awal** memakai jalur semula. Pada pengulangan berikutnya, penanda tambahan mencatat pengiriman ke panel, pemrosesan `Ready`, kembalinya server ke antrean dan pemrosesan frame klien.
- **Langsung** mengirim dari panel ke antrean server tanpa thread penerus. Lonjakan masih muncul. Mengganti antrean server dengan `std::sync::mpsc` memperpendek tahap itu, tetapi pada sampel 93,7498 ms penulis masih menunggu 45,8482 ms dan klien 46,6281 ms.
- **MPSC dan Select** memakai MPSC pada klien tes dan `Select` pada penulis. Varian langsung tetap memakai MPSC pada server. Varian dengan penerus mengembalikan antrean Crossbeam lalu memakai `Select` pada penerus dan server.
- **Pembanding lama dan baru** memakai biner yang sama dengan pilihan cara menunggu saat mulai. Keduanya menggunakan antrean Crossbeam asli. Urutan lama–baru dibalik pada pasangan kedua. Semua penanda dan pilihan sementara sudah dilepas.

## Keputusan

Pada Crossbeam Channel 0.5.17, `recv` dan `recv_timeout` dapat memanggil `thread::yield_now` beberapa kali sebelum memblokir ketika antrean kosong. [SessionReceiver](../crates/server/src/session/receiver.rs) memakai `Select` agar thread langsung mendaftarkan diri untuk dibangunkan sesudah pemeriksaan pertama. Server, penerus panel, penulis pipe, penerus GUI dan klien tes menggunakan cara tunggu ini. Antrean, urutan event, batas kapasitas, tenggat dan protokol tetap sama.

Dalam 300 sampel per pembanding, waktu terlama dari pengambilan event oleh penerus sampai diterima server turun dari 24,8410 ms menjadi 0,1612 ms. Median perjalanan penuh berubah dari 0,3223 ms menjadi 0,3358 ms. Enam percobaan pembanding baru lulus. Beban CPU berbeda antarpercobaan dan waktu penjadwalan OS tidak diukur langsung. Hasil ini mendukung perubahan cara menunggu, tetapi belum menjamin batas latensi saat mesin jenuh. Hasil tes tanpa penanda ada di [TODO.md](../TODO.md).
