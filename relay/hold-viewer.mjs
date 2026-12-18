// Olcum icin: baglan, dogrula, N saniye boyunca kareleri say, cik.
// Kullanim: RELAY_URL=wss://... node hold-viewer.mjs <kod> <sifre> <saniye>
import { pbkdf2Sync, createHmac } from 'node:crypto';

const [code, password, secs] = process.argv.slice(2);
const base = process.env.RELAY_URL || 'ws://127.0.0.1:8787/ws';
const hold = Number(secs || 60) * 1000;
const ws = new WebSocket(`${base}?role=viewer&code=${code}`);
let frames = 0;
let bytes = 0;

const proof = (nonce) => {
  const key = pbkdf2Sync(password, code, 100_000, 32, 'sha256');
  return createHmac('sha256', key).update(nonce).digest('hex');
};

ws.binaryType = 'arraybuffer';
ws.onmessage = (e) => {
  // Ikili kare (sikistirilmis): yalniz say, cozme.
  if (typeof e.data !== 'string') { frames++; bytes += e.data.byteLength; return; }
  const m = JSON.parse(e.data);
  if (m.type === 'auth_challenge') ws.send(JSON.stringify({ type: 'auth_proof', proof: proof(m.nonce) }));
  else if (m.type === 'paired') console.log('paired');
  else if (m.type === 'frame') { frames++; bytes += e.data.length; }
};

setTimeout(() => {
  console.log(`kare: ${frames} | bayt: ${bytes} | kare basi: ${frames ? (bytes / frames).toFixed(1) : 0} B`);
  ws.close();
  process.exit(0);
}, hold);
