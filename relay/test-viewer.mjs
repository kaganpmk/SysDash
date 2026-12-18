// Yerel röleye viewer olarak bağlan, kimlik doğrulamasını geç, gelen kareleri doğrula.
// Kullanım: node test-viewer.mjs <6-haneli-kod> <şifre>   (host ayrı çalışıyor olmalı)
import { pbkdf2Sync, createHmac } from 'node:crypto';

const code = process.argv[2];
const password = process.argv[3];
if (!code || !password) {
  console.error('kullanım: node test-viewer.mjs <kod> <şifre>');
  process.exit(2);
}

const PORT = process.env.PORT || '8787';
// Uzak role icin: RELAY_URL=wss://host/ws node test-viewer.mjs <kod> <sifre>
const base = process.env.RELAY_URL || `ws://127.0.0.1:${PORT}/ws`;
const url = `${base}?role=viewer&code=${code}`;
const ws = new WebSocket(url);
let frames = 0;
let first = null;
let paired = false;
const t0 = Date.now();

function proof(nonce) {
  const key = pbkdf2Sync(password, code, 100_000, 32, 'sha256');
  return createHmac('sha256', key).update(nonce).digest('hex');
}

ws.onmessage = (e) => {
  const d = e.data;
  let msg = null;
  try {
    msg = JSON.parse(d);
  } catch {
    /* kare değil */
  }

  if (msg && msg.type) {
    console.log('durum:', d);
    if (msg.type === 'auth_challenge') {
      ws.send(JSON.stringify({ type: 'auth_proof', proof: proof(msg.nonce) }));
    }
    if (msg.type === 'paired') paired = true;
    return;
  }

  frames++;
  if (!first) first = msg;
};

ws.onerror = () => {
  console.log('WS HATASI');
  process.exit(2);
};

setTimeout(() => {
  console.log(`\n${((Date.now() - t0) / 1000).toFixed(1)} sn içinde ${frames} kare geldi (paired=${paired})`);
  if (first) {
    console.log('ilk kare:', JSON.stringify(first).slice(0, 400));
    const checks = [
      ['v=2', first.v === 2],
      ['cpu.pct 0-100', typeof first.cpu?.pct === 'number' && first.cpu.pct >= 0 && first.cpu.pct <= 100],
      ['ram.pct 0-100', typeof first.ram?.pct === 'number' && first.ram.pct >= 0 && first.ram.pct <= 100],
      ['net.downMbps sayı', typeof first.net?.downMbps === 'number'],
      ['disks dizi', Array.isArray(first.disks)],
      ['uptimeSec sayı', typeof first.uptimeSec === 'number'],
      ['host adı var', typeof first.host === 'string' && first.host.length > 0],
    ];
    let ok = 0;
    for (const [n, c] of checks) {
      console.log(`  ${c ? '✓' : '✗'} ${n}`);
      if (c) ok++;
    }
    console.log(`\nSONUC: ${ok}/${checks.length} alan doğru, ${frames} kare`);
    process.exit(ok === checks.length && frames >= 2 ? 0 : 1);
  }
  console.log('HİÇ KARE GELMEDİ');
  process.exit(1);
}, 6000);
