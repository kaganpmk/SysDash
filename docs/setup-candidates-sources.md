# SysDash README — setup fotoğrafı adayları

Toplanma tarihi: 2026-12-13 · Kaynak: Unsplash + Pexels (ücretsiz, ticari kullanıma açık lisanslar)
Açıklamalar kaynak sayfadaki başlık/açıklama metninden **birebir** alındı (bu oturumda görsel model yok).
`mean_lum` = PIL ile gri tonlamada ortalama parlaklık (0–255); düşük değer = karanlık/loş fotoğraf.

| Dosya | Kaynak URL | Lisans | Çözünürlük | mean_lum | Kaynak sayfadaki açıklama |
|---|---|---|---|---|---|
| `unsplash-desk-3mon.jpg` | https://unsplash.com/photos/three-flat-screen-computer-monitor-on-desk-hRQ526qfvIQ | Unsplash License (ücretsiz, ticari OK, atıf zorunlu değil) | 3000×2000 | 89.7 | "three flat screen computer monitor on desk" — Matt Pike (@mjp_tw) |
| `unsplash-desk-3mon-alt.jpg` | https://unsplash.com/photos/three-computer-monitors-sitting-on-top-of-a-desk-YiTRgdM7YIM | Unsplash License | 3000×2475 | 127.6 | "Three computer monitors sitting on top of a desk" / "Home office studio" |
| `pexels-desk-tablet-monitor.jpg` | https://www.pexels.com/photo/a-modern-home-desk-setup-with-a-computer-and-a-tablet-20694722/ | Pexels License (ücretsiz, ticari OK, atıf zorunlu değil) | 3000×2000 | 40.5 | "Stylish home office setup featuring a tablet, mechanical keyboard, and large monitor for a contemporary workspace." |
| `pexels-imac-ipad.jpg` | https://www.pexels.com/photo/white-tablet-computer-on-apple-magic-keyboard-near-apple-magic-mouse-38544/ | Pexels / CC0 (Pixabay import) | 4288×2848 | 194.0 | "Sleek home office setup featuring an iMac and iPad showcasing apps." |
| `pexels-tablet-monitor-stylus.jpg` | https://www.pexels.com/photo/pen-and-tablet-on-table-17202976/ | Pexels License | 2998×2000 | 147.9 | "A modern workspace featuring a tablet, stylus, keyboard, monitor, and potted plant." |
| `pexels-dark-dual-monitor.jpg` | https://www.pexels.com/photo/computer-with-two-displays-standing-on-a-desk-in-a-dimly-lit-room-18304031/ | Pexels License | 2560×1707 | 43.2 | "A dimly lit modern computer desk setup featuring dual monitors, a keyboard, and gaming accessories." |

## Notlar
- Hiçbir adayda **üç monitör + iPad aynı karede** yok. Eksenler ayrı ayrı kapsandı:
  3 monitör → `unsplash-desk-3mon*`, iPad/tablet + klavye → `pexels-desk-tablet-monitor`,
  `pexels-imac-ipad`, `pexels-tablet-monitor-stylus`, karanlık aydınlatma → `pexels-dark-dual-monitor`.
- iPad ekranının dik ve büyük göründüğü en uygun kare: `pexels-imac-ipad.jpg` (iPad Magic Keyboard
  üzerinde, iMac yanında) — ancak masa beyaz ve aydınlatma parlak (mean_lum 194), koyu temayla
  kontrast oluşturur.
- Karanlık + tablet + monitör kombinasyonuna en yakın kare: `pexels-desk-tablet-monitor.jpg`.
- Unsplash+ (premium) sonuçları elendi: `G1t0txI5jxs`, `4WTgpQrHTg8`, `jKvCdJ6j4ag`, `7EyocqgO8Lc`
  (`plus.unsplash.com` = abonelik gerektirir, ücretsiz lisans kapsamı dışı).
