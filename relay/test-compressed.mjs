// Sikistirilmis kare akisini dogrular: 1 bayt baslik + deflate JSON.
// Kullanim: RELAY_URL=ws://127.0.0.1:8795/ws node test-compressed.mjs <kod> <sifre> [saniye]
import { pbkdf2Sync, createHmac } from 'node:crypto';
import { inflateRawSync } from 'node:zlib';

const [code, password, secs] = process.argv.slice(2);
const base = process.env.RELAY_URL || 'ws://127.0.0.1:8795/ws';
const hold = Number(secs || 8) * 1000;
const ws = new WebSocket(`${base}?role=viewer&code=${code}`);
ws.binaryType = 'arraybuffer';

let frames = 0, wire = 0, plain = 0, bad = 0, first = null, paired = false;

const proof = (nonce) => {
  const key = pbkdf2Sync(password, code, 100_000, 32, 'sha256');
  return createHmac('sha256', key).update(nonce).digest('hex');
};

ws.onmessage = (e) => {
  if (typeof e.data === 'string') {
    const m = JSON.parse(e.data);
    if (m.type === 'auth_challenge') ws.send(JSON.stringify({ type: 'auth_proof', proof: proof(m.nonce) }));
    else if (m.type === 'paired') { paired = true; console.log('paired'); }
    else if (m.type === 'auth_failed') { console.log('AUTH FAILED'); process.exit(1); }
    return;
  }
  const buf = new Uint8Array(e.data);
  const kind = buf[0];
  const body = buf.subarray(1);
  let text;
  try {
    text = kind === 0x01 ? inflateRawSync(body).toString('utf8') : new TextDecoder().decode(body);
  } catch (err) {
    bad++; return;
  }
  frames++; wire += buf.length; plain += text.length;
  if (!first) first = JSON.parse(text);
};

setTimeout(() => {
  console.log(`paired=${paired} kare=${frames} hatali=${bad}`);
  console.log(`tel: ${wire} B | duz: ${plain} B | kare basi tel: ${frames ? (wire / frames).toFixed(1) : 0} B | kazanç: ${plain ? (100 - wire / plain * 100).toFixed(1) : 0}%`);
  if (first) {
    const keys = ['cpu', 'ram', 'gpu', 'net', 'uptimeSec'];
    console.log('alanlar:', keys.map((k) => `${k}=${first[k] !== undefined ? 'var' : 'YOK'}`).join(' '));
    console.log('gpu:', first.gpu && first.gpu.name, '| vendor:', first.gpu && first.gpu.vendor);
  }
  process.exit(frames > 0 && bad === 0 ? 0 : 1);
}, hold);
