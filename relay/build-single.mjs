// SysDash Remote — tek dosya paketleyici.
//
// Cloudflare panelinden (dashboard) yapıştırarak yayınlamak için `src/worker.js`,
// `src/room.js` ve `public/` içeriğini TEK bir .js dosyasında birleştirir.
// Çıktı: dist/sysdash-worker.js
//
// Kullanım: node build-single.mjs
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const read = (p) => readFileSync(join(here, p), 'utf8');

// Şablon dizesine gömülecek metni kaçır: ters tırnak, ${ ve ters bölü.
const esc = (s) => s.replace(/\\/g, '\\\\').replace(/`/g, '\\`').replace(/\$\{/g, '\\${');

const room = read('src/room.js')
  // room.js kendi başına import/export ediyor; tek dosyada export'ları sadeleştir.
  .replace(/^export\s+\{[^}]*\};?\s*$/gm, '')
  .replace(/^export\s+class\s+Room/m, 'class Room');

const worker = read('src/worker.js')
  .replace(/^import\s+\{[^}]*\}\s+from\s+'\.\/room\.js';?\s*$/gm, '')
  .replace(/^export\s+\{\s*Room\s*\};?\s*$/gm, '')
  .replace(/^export\s+default\s+\{/m, 'const worker = {')
  .replace(/^export\s+default\s+/m, 'const worker = ')
  // room.js ile ayni adi kullanan ust duzey sabitler cakisir; worker tarafini yeniden adlandir.
  .replace(/\bCODE_RE\b/g, 'WORKER_CODE_RE');

const html = esc(read('public/index.html'));
const manifest = esc(read('public/manifest.webmanifest'));

const out = `// SysDash Remote — TEK DOSYA (Cloudflare panelinden yapıştırmak için).
// Üretildi: build-single.mjs — elle düzenleme, kaynak dosyaları düzenle.
// Gerekli ayarlar (panel):
//   1) Durable Object binding: değişken adı ROOMS, sınıf Room
//   2) Custom domain: sysdash.alperpamuk.me

const VIEWER_HTML = \`${html}\`;
const VIEWER_MANIFEST = \`${manifest}\`;

${room}

${worker}

// Statik dosyalar gömülü olduğu için ASSETS binding'i gerekmez.
const __origFetch = worker.fetch;
worker.fetch = async function (request, env) {
  const url = new URL(request.url);
  if (url.pathname === '/manifest.webmanifest') {
    return new Response(VIEWER_MANIFEST, {
      headers: { 'content-type': 'application/manifest+json; charset=utf-8', 'cache-control': 'no-cache' },
    });
  }
  if (url.pathname === '/' || url.pathname === '/index.html') {
    return new Response(VIEWER_HTML, {
      headers: { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-cache' },
    });
  }
  return __origFetch(request, env);
};

export { Room };
export default worker;
`;

mkdirSync(join(here, 'dist'), { recursive: true });
writeFileSync(join(here, 'dist', 'sysdash-worker.js'), out, 'utf8');
console.log('yazildi: dist/sysdash-worker.js', (out.length / 1024).toFixed(1), 'KB');
