# SysDash Remote — röle + iPad viewer

PC'deki SysDash, iPad'e **1 Hz** canlı sistem verisi gönderir. Arada Cloudflare Worker +
Durable Object rölesi var; iki cihaz aynı ağda olmak zorunda değil, port açılmaz.

```
SysDash.exe (WPF) --wss--> sysdash.alperpamuk.me (Worker + DO) --wss--> iPad Safari
      host                              röle                            viewer
```

Sözleşme: [`PROTOCOL.md`](./PROTOCOL.md). Bu klasördeki kod o sözleşmeyi uygular.

## Dosyalar

| Dosya | İş |
|---|---|
| `wrangler.toml` | Worker + `ROOMS` Durable Object binding, `sysdash.alperpamuk.me` custom domain |
| `package.json` | `wrangler` devDependency, `dev`/`deploy`/`check` betikleri |
| `src/worker.js` | `GET /` viewer, `GET /ws` WebSocket yükseltmesi, `GET /health` |
| `src/room.js` | Durable Object: oda başına host/viewer eşleştirme, kare aktarımı, kapatma kodları |
| `public/index.html` | iPad viewer (tek dosya, framework/CDN yok) |
| `public/manifest.webmanifest` | PWA manifest (`display: standalone`) |

## Gereksinimler

- Node.js 18+ (wrangler için)
- Cloudflare hesabı ve **aynı hesapta** `alperpamuk.me` zone'u (custom domain bunu ister)
- Durable Object: free plan `new_sqlite_classes` ile çalışır (storage kullanılmıyor, sınıf yine de SQLite tabanlı)

## Deploy (Alper kendi hesabından)

```bash
cd remote
npm install                 # wrangler'ı kurar
npx wrangler login          # tarayıcıda Cloudflare hesabına giriş
npx wrangler deploy         # Worker + DO + custom domain
```

`wrangler deploy` sonrası:

1. `sysdash.alperpamuk.me` DNS kaydı otomatik oluşur (custom domain). Zone aynı hesapta değilse
   wrangler hata verir — o durumda domaini Cloudflare'e taşı veya `[[routes]]` bloğunu kaldırıp
   `*.workers.dev` adresiyle devam et.
2. Sağlık kontrolü: `curl https://sysdash.alperpamuk.me/health` → `{"ok":true,...}`
3. iPad'de Safari → `https://sysdash.alperpamuk.me/` → kodu yaz.
4. Tam ekran için: Paylaş → **Ana Ekrana Ekle** (manifest `display: standalone`).

## Yerel geliştirme

```bash
cd remote
npx wrangler dev            # http://localhost:8787
```

`wrangler dev` yerel workerd çalıştırır; Durable Object ve WebSocket yerelde de çalışır.
Viewer'ı `http://localhost:8787/` üzerinden açabilirsin (localhost'ta `ws://` kullanılır).

## Uç noktalar

| Uç | Davranış |
|---|---|
| `GET /` | Viewer sayfası (`public/index.html`) |
| `GET /health` | `{"ok":true,"service":"sysdash-remote","protocol":1,"ts":...}` |
| `GET /ws?role=host\|viewer&code=NNNNNN` | WebSocket yükseltmesi |

`/ws` doğrulaması: `role` `host`/`viewer` değilse, `code` yoksa veya 6 haneli rakam değilse **400**;
`Upgrade: websocket` yoksa **426**; `GET` dışı metot **405**.

Oda adı = kod → `env.ROOMS.idFromName(code)`. Aynı kod = aynı oda.

## Kapatma kodları (PROTOCOL.md §2)

| Kod | Anlam | Nerede |
|---|---|---|
| `4401` | host gitti | host kapanınca tüm viewer'lara `{"type":"host_gone"}` sonrası |
| `4404` | kod bulunamadı | viewer 30 sn host'suz beklediyse |
| `4409` | kod çakışması | aynı koda ikinci host bağlandığında **eski** host'a |
| `4429` | çok fazla deneme | aynı IP'den 1 dakikada 20'den fazla başarısız kod denemesi |

Durum mesajları: `paired`, `waiting`, `viewer_joined`, `viewer_left`, `host_gone`.

## Tasarım notları / sınırlar

- **Veri saklanmaz.** Oda durumu yalnız bellekte; KV/D1/storage yok. Viewer yokken host'un kareleri
  düşer, yeni viewer bir sonraki kareyi bekler.
- **Hibernation kullanılmıyor.** `ctx.acceptWebSocket` yerine standart `server.accept()`: DO uyutulsa
  oda durumu kaybolurdu, açık soket DO'yu ayakta tutuyor.
- **Rate limit odası başınadır.** Sayaç Durable Object belleğinde tutulduğu için yalnız *aynı koda*
  yapılan tekrar denemeleri sayar; rastgele kodları deneyen bir saldırgan her kod için ayrı DO'ya
  düşer. Kart bu davranışı istedi (bellek sayaç, kalıcı depolama yok); global limit gerekirse
  Cloudflare WAF rate limiting kuralı eklenmeli.
- **`/` ve `/index.html` assets katmanından `/` olarak istenir.** Cloudflare assets katmanı
  `/index.html` isteğini `/` adresine 307 ile yönlendirir; worker `/` isteğini `/index.html`'e
  çevirseydi sonsuz yönlendirme döngüsü olurdu (wrangler dev'de gerçekten oldu, düzeltildi).
- **Kare boyutu** 2 KB'ı geçmemeli (PROTOCOL.md §3). Röle içeriği ayrıştırmaz, boyut da ölçmez —
  sınır host tarafında.
- Ağ kartında yüzde alanı yok; bar **0–100 Mbit/s** ölçeğine göre çizilir (kartta yazar).
- `disks[].pct === -1` → bar çizilmez, yalnız boyut yazılır. `null` alanlar `--` görünür.

## Doğrulama

```bash
cd remote
node --check src/worker.js && node --check src/room.js
npx --yes wrangler@latest deploy --dry-run --outdir /tmp/wr-out
```

`--dry-run` deploy etmez, hesap gerektirmez; yalnız bundle'ı derler.
