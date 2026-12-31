# Overworld dari Bedrock Dedicated Server 1.26.70.3

Mode eksperimental untuk protokol 2259. Bedrock Dedicated Server (BDS) resmi membuat terrain, gua, struktur, ore, vegetasi dan biome. Axolotl-Rs membaca hasilnya, melayani pemain lewat transport Rust dan menyimpan edit secara terpisah. Mode flat tetap bawaan.

## Buat sumber world

Pakai Linux x86-64, Python 3.10+, Git dan toolchain di [panduan build](README.md). Siapkan instalasi bersih [BDS Linux 1.26.70.3](https://www.minecraft.net/bedrockdedicatedserver/bin-linux/bedrock-server-1.26.70.3.zip) sesuai lisensi Minecraft. Binary dan pack resmi tidak disertakan. Pakai mesin terisolasi dan blokir akses masuk dari luar ke proses generator. BDS berjalan sementara dengan autentikasi online mati, perintah aktif, signaling di 127.0.0.1, port 49279 dan pengumuman LAN mati. Pengaturan alamat signaling tidak membatasi semua socket UDP.

Jalankan dari root repo. Contoh memakai instalasi di /opt/bds dan checkout BedrockData di sebelah repo. Alat membaca tabel state dari commit yang dikunci composer.lock.

~~~sh
git clone --depth 1 --branch 6.11.0 https://github.com/axolotl-pm/BedrockData.git ../BedrockData
cargo build --locked --example bds_export
mkdir -p worlds
python3 -B rust/tools/bds.py /opt/bds ../BedrockData worlds/source-12345 --seed 12345 --radius 4
~~~

Gunakan path output baru dan seed angka bertanda 64-bit. Radius 2–32 dihitung dalam chunk dari chunk spawn. Radius 4 menghasilkan 9 × 9 chunk. Alat menolak perbedaan versi atau seed. Jika BDS belum selesai memuat area saat perintah dijalankan, ulangi dengan `--wait 30` (bawaan 12 detik per area).

## Aktifkan generasi saat eksplorasi

Jalankan satu worker sebelum Axolotl-Rs dan biarkan aktif di terminal terpisah.

~~~sh
python3 -B rust/tools/bds.py /opt/bds ../BedrockData worlds/source-12345 --seed 12345 --watch
~~~

Gunakan nama world Rust baru. Contoh server.properties

~~~properties
level-name=vanilla-12345
level-type=bds
bds-source=worlds/source-12345
level-seed=12345
view-distance=4
~~~

Jalankan server seperti biasa. Jika level-seed kosong, Rust membaca seed dari manifest. Server mengambil X/Z spawn dari BDS dan menghitung Y dari blok teratas. Tanpa direktori requests saat startup, hanya area yang sudah diekspor yang tersedia. Saat worker aktif, Rust meminta area 9 × 9 melalui requests. Worker memproses satu area per giliran dan menerbitkannya ke regions lewat rename setelah validasi. Server mencoba lagi pada tick berikutnya. Area yang belum siap tidak dikirim, diedit atau dijadikan tujuan teleport. Jika worker berhenti, jalankan kembali dengan argumen yang sama. Permintaan yang belum selesai tetap ada.

**Cadangkan bersama** folder sumber termasuk regions, folder level-name, dan players. Jangan mengubah manifest, mengganti sumber, atau membuka db milik Axolotl-Rs di BDS. Server memeriksa SHA-256 file sumber dan mengikat edit pada isi chunk asal. World flat lama tetap memakai penanda dan format sebelumnya.

## Cakupan dan batas

- BDS berjalan di direktori sementara baru per permintaan dengan seed yang sama. Ticking area memuat chunk. Agar BDS menyimpan chunk tanpa edit, alat menaruh barrier hanya di udara pada Y=319 lalu mengembalikan udara. Ekspor memerlukan dua konfirmasi per chunk, shutdown bersih, status final, biome dan subchunk terbawah. Pembaca LevelDB bekerja pada salinan sementara.
- Perubahan tick saat generasi dan urutan pemuatan antardaerah bisa memengaruhi hasil. Belum ada pembuktian kesamaan setiap blok dengan satu sesi Bedrock berkelanjutan. Satu area baru bisa memakan puluhan detik. Semua chunk yang dimuat masih disimpan di RAM. Pantau RAM dan disk saat eksplorasi.
- Hanya Overworld Y -64 sampai 319. Konversi mempertahankan indeks palet, dua lapisan blok, biome 3D dan NBT block entity untuk jaringan. State yang tidak dikenal menghentikan ekspor. Edit mengganti lapisan utama dan menyembunyikan block entity asal pada posisi itu.
- Perilaku mengikuti implementasi gameplay Rust. Entity BDS, isi inventaris bawaan struktur, loot, simulasi cairan, redstone, lighting, Nether dan End belum terintegrasi. Belum diuji dengan perangkat Bedrock fisik.

## Uji integrasi

Gunakan sumber yang baru dibuat. Tes terakhir meminta area tambahan dan perlu worker aktif.

~~~sh
export AXOLOTL_BDS_SOURCE="$PWD/worlds/source-12345"
cargo test --locked bds_export_roundtrip -- --ignored
cargo test --locked encrypted_bds_spawn -- --ignored
cargo test --locked bds_new_region -- --ignored
~~~
