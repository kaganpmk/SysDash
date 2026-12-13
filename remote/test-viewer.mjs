// Yerel röleye viewer olarak bağlan, gelen kareleri doğrula.
const code = process.argv[2];
const url = `ws://127.0.0.1:8787/ws?role=viewer&code=${code}`;
const ws = new WebSocket(url);
let frames = 0;
let first = null;
const t0 = Date.now();

ws.onmessage = (e) => {
  const d = e.data;
  if (d.startsWith('{') && d.includes('"type"')) {
    console.log('durum:', d);
    return;
  }
  frames++;
  if (!first) first = JSON.parse(d);
};

ws.onerror = () => { console.log('WS HATASI'); process.exit(2); };

setTimeout(() => {
  console.log(`\n${((Date.now() - t0) / 1000).toFixed(1)} sn içinde ${frames} kare geldi`);
  if (first) {
    console.log('ilk kare:', JSON.stringify(first).slice(0, 400));
    const checks = [
      ['v=1', first.v === 1],
      ['cpu.pct 0-100', typeof first.cpu?.pct === 'number' && first.cpu.pct >= 0 && first.cpu.pct <= 100],
      ['ram.pct 0-100', typeof first.ram?.pct === 'number' && first.ram.pct >= 0 && first.ram.pct <= 100],
      ['net.downMbps sayı', typeof first.net?.downMbps === 'number'],
      ['disks dizi', Array.isArray(first.disks)],
      ['uptimeSec sayı', typeof first.uptimeSec === 'number'],
      ['host adı var', typeof first.host === 'string' && first.host.length > 0],
    ];
    let ok = 0;
    for (const [n, c] of checks) { console.log(`  ${c ? '✓' : '✗'} ${n}`); if (c) ok++; }
    console.log(`\nSONUC: ${ok}/${checks.length} alan doğru, ${frames} kare`);
    process.exit(ok === checks.length && frames >= 2 ? 0 : 1);
  }
  console.log('HİÇ KARE GELMEDİ');
  process.exit(1);
}, 6000);
