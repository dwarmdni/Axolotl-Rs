# Overworld otomatis dengan Bedrock Dedicated Server

Mode eksperimental untuk Linux x86-64, Bedrock **1.26.70.3**, protokol 2259. Axolotl-Rs mengelola seluruh proses dari satu perintah. BDS resmi membuat terrain, struktur, gua, ore, vegetasi dan biome. Rust membaca chunk, melayani pemain, dan menyimpan perubahan blok.

## Mulai

Pilih nama world baru jika sudah ada world flat. Contoh `server.properties`

~~~properties
level-name=vanilla
level-type=bds
level-seed=12345
~~~

Jalankan binary [hasil build](README.md) dari direktori server.

~~~sh
./axolotl-rs
~~~

**Saat pertama kali dijalankan**, mode ini mengunduh [BDS Linux dari Minecraft](https://www.minecraft.net/bedrockdedicatedserver/bin-linux/bedrock-server-1.26.70.3.zip) jika direktori `bds/` belum ada. Pastikan penggunaan BDS sesuai [EULA Minecraft](https://www.minecraft.net/eula). Siapkan ruang untuk arsip sekitar 98 MiB, instalasi sekitar 320 MiB, dan world. Axolotl-Rs memeriksa SHA-256 arsip sebelum ekstraksi dan binary sebelum digunakan. Binary dan pack resmi tidak disertakan di repo.

Jika sudah punya instalasi bersih, tambahkan `bds-dir=/opt/bds` agar server langsung memakainya. Direktori yang ada tidak ditimpa. Jika unduhan gagal atau versinya berbeda, startup berhenti dengan pesan kesalahan. Mode flat tetap bawaan dan tidak mengunduh BDS.

## Selama server berjalan

- Pada world baru, tunggu log `[BDS] Published 81 chunks` dan `Listening on`. Server mengambil X/Z spawn dari BDS dan mencari permukaan untuk menentukan Y. Seed kosong menghasilkan seed acak yang disimpan. Seed teks mengikuti konversi Axolotl-Rs. Jika membuka world dengan seed berbeda, server menolak startup.
- Saat pemain mendekati area baru, Rust menjalankan BDS sementara di latar belakang untuk membuat region 9 × 9 chunk. Area yang belum siap tidak dikirim atau dijadikan tujuan teleport. Jika generasi gagal, server mencatat penyebabnya dan mencoba lagi setelah 30 detik selama area masih diminta.
- `stop` atau Ctrl+C menghentikan server beserta generator. Area yang belum selesai dibuang. Pada restart, server memakai kembali chunk dan edit yang tersimpan. Tidak perlu menjalankan worker, Python, Git atau perintah ekspor terpisah.
- BDS memakai direktori kerja sementara dengan `max-players=0`, perintah aktif, autentikasi online mati, signaling di 127.0.0.1, port dinamis dan pengumuman LAN mati. Batasi akses masuk dengan firewall. Pengaturan alamat signaling tidak membatasi semua socket UDP.

## Penyimpanan dan kompatibilitas

Cadangkan **ketiga direktori** berikut bersama saat server berhenti. Sertakan folder tersembunyi.

- `worlds/.bds/<level-name>/` menyimpan manifest, chunk dasar dan subdirektori `regions/`. Opsi `bds-source` tetap bisa menunjuk ke sumber terpisah dari versi awal PR.
- `worlds/<level-name>/` menyimpan metadata, edit pemain dan container Rust. Jangan membuka database ini dengan BDS.
- `players/` menyimpan profil pemain.

Rust memeriksa sidik jari setiap chunk dan mengikat edit ke data asal. Jangan mengganti sumber setelah bermain. World flat lama tetap menggunakan format sebelumnya.

## Batas implementasi

Setiap region dibuat oleh BDS di world sementara dengan seed yang sama. Agar BDS menyimpan chunk yang belum diedit, generator menaruh lalu menghapus baris barrier di udara Y=319 sebelum ekspor. Publikasi memerlukan konfirmasi pemulihan udara, shutdown BDS, status final, palet valid dan semua chunk lengkap. Urutan pemuatan dan tick bisa menghasilkan perbedaan dibanding satu sesi Bedrock berkelanjutan. Satu region baru bisa memakan puluhan detik. Semua chunk yang sudah dimuat masih berada di RAM.

Hanya Overworld Y -64 sampai 319. Konversi mempertahankan indeks palet, dua lapisan blok, biome 3D dan NBT block entity untuk jaringan. Edit mengganti lapisan utama dan menyembunyikan block entity asal pada posisi itu. Gameplay masih mengikuti port Rust. Entity BDS, inventaris bawaan struktur, loot, simulasi cairan, redstone, lighting, Nether dan End belum terintegrasi. Pengujian perangkat Bedrock fisik masih diperlukan.

## Tes integrasi

Jalankan dari root repo setelah world contoh selesai dibuat. Tes area baru memakai instalasi BDS dan world sementara sendiri.

~~~sh
export AXOLOTL_BDS_DIR="$PWD/bds"
export AXOLOTL_BDS_SOURCE="$PWD/worlds/.bds/vanilla"
cargo test --locked bds -- --ignored --test-threads=1
~~~

Tabel runtime ID tertanam dalam binary. Untuk memperbarui data protokol, `python3 rust/tools/registries.py /path/to/BedrockData` juga membuat `bds_states.zlib` dari revisi BedrockData yang dikunci.
