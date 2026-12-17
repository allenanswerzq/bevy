const W = 800;
const H = 500;
const canvas = document.createElement('canvas');
canvas.width = W;
canvas.height = H;
canvas.style.width = W + 'px';
canvas.style.height = H + 'px';
document.body.appendChild(canvas);
const ctx = canvas.getContext('2d');

// Background
const bg = ctx.createLinearGradient(0, 0, W, H);
bg.addColorStop(0, '#0b1120');
bg.addColorStop(1, '#172033');
ctx.fillStyle = bg;
ctx.fillRect(0, 0, W, H);

function card(x, y, w, h) {
  ctx.save();
  ctx.shadowColor = 'rgba(0, 0, 0, 0.35)';
  ctx.shadowBlur = 14;
  ctx.shadowOffsetY = 5;
  ctx.fillStyle = '#131c2e';
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, 14);
  ctx.fill();
  ctx.restore();
  ctx.strokeStyle = 'rgba(148, 163, 184, 0.16)';
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, 14);
  ctx.stroke();
}

// Header
ctx.fillStyle = '#f8fafc';
ctx.font = 'bold 22px sans-serif';
ctx.textAlign = 'left';
ctx.textBaseline = 'alphabetic';
ctx.fillText('Bee Runtime Telemetry', 24, 38);

ctx.fillStyle = '#94a3b8';
ctx.font = '13px sans-serif';
ctx.fillText('Q4 throughput, latency distribution, and backend mix', 24, 58);

// 3 KPI cards
const kpis = [
  { label: 'Requests / sec', value: '14,820', delta: '+18.4%', color: '#38bdf8' },
  { label: 'Median Latency', value: '11.2 ms', delta: '-6.1%', color: '#34d399' },
  { label: 'Cache Hit Rate', value: '94.6%', delta: '+2.3%', color: '#c084fc' },
];
kpis.forEach((k, i) => {
  const x = 24 + i * 256;
  card(x, 76, 240, 82);
  ctx.fillStyle = '#94a3b8';
  ctx.font = '12px sans-serif';
  ctx.textAlign = 'left';
  ctx.fillText(k.label, x + 16, 100);
  ctx.fillStyle = '#f8fafc';
  ctx.font = 'bold 24px sans-serif';
  ctx.fillText(k.value, x + 16, 134);
  ctx.fillStyle = k.color;
  ctx.font = 'bold 13px sans-serif';
  ctx.textAlign = 'right';
  ctx.fillText(k.delta, x + 224, 134);
});

// Left main card: bar chart + smooth trend line
card(24, 174, 488, 302);
ctx.fillStyle = '#e2e8f0';
ctx.font = 'bold 15px sans-serif';
ctx.textAlign = 'left';
ctx.fillText('Monthly Throughput & Trend', 42, 202);

// Grid lines
const chartL = 64;
const chartR = 492;
const chartT = 224;
const chartB = 434;
ctx.strokeStyle = 'rgba(148, 163, 184, 0.14)';
ctx.lineWidth = 1;
ctx.font = '11px sans-serif';
ctx.fillStyle = '#64748b';
ctx.textAlign = 'right';
ctx.textBaseline = 'middle';
for (let step = 0; step <= 4; step++) {
  const y = chartB - (step / 4) * (chartB - chartT);
  ctx.beginPath();
  ctx.moveTo(chartL, y);
  ctx.lineTo(chartR, y);
  ctx.stroke();
  ctx.fillText(String(step * 25), chartL - 10, y);
}

const months = ['Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const bars = [42, 61, 54, 78, 69, 91];
const trend = [48, 66, 61, 84, 77, 95];

// Bars with gradient fill
bars.forEach((v, i) => {
  const bw = 42;
  const cx = chartL + 36 + i * 70;
  const bh = (v / 100) * (chartB - chartT);
  const top = chartB - bh;
  const g = ctx.createLinearGradient(0, top, 0, chartB);
  g.addColorStop(0, '#38bdf8');
  g.addColorStop(1, '#4f46e5');
  ctx.fillStyle = g;
  ctx.beginPath();
  ctx.roundRect(cx - bw / 2, top, bw, bh, [8, 8, 0, 0]);
  ctx.fill();

  ctx.fillStyle = '#94a3b8';
  ctx.font = '12px sans-serif';
  ctx.textAlign = 'center';
  ctx.textBaseline = 'top';
  ctx.fillText(months[i], cx, chartB + 10);
});

// Area + line overlay
const pts = trend.map((v, i) => ({
  x: chartL + 36 + i * 70,
  y: chartB - (v / 100) * (chartB - chartT),
}));
const areaGrad = ctx.createLinearGradient(0, chartT, 0, chartB);
areaGrad.addColorStop(0, 'rgba(244, 114, 182, 0.32)');
areaGrad.addColorStop(1, 'rgba(244, 114, 182, 0.0)');
ctx.fillStyle = areaGrad;
ctx.beginPath();
ctx.moveTo(pts[0].x, chartB);
pts.forEach((p) => ctx.lineTo(p.x, p.y));
ctx.lineTo(pts[pts.length - 1].x, chartB);
ctx.closePath();
ctx.fill();

ctx.strokeStyle = '#f472b6';
ctx.lineWidth = 3;
ctx.lineCap = 'round';
ctx.lineJoin = 'round';
ctx.beginPath();
pts.forEach((p, i) => (i === 0 ? ctx.moveTo(p.x, p.y) : ctx.lineTo(p.x, p.y)));
ctx.stroke();

pts.forEach((p) => {
  ctx.fillStyle = '#131c2e';
  ctx.strokeStyle = '#f472b6';
  ctx.lineWidth = 2.5;
  ctx.beginPath();
  ctx.arc(p.x, p.y, 5, 0, Math.PI * 2);
  ctx.fill();
  ctx.stroke();
});

// Right card: Donut chart + legend
card(528, 174, 248, 302);
ctx.fillStyle = '#e2e8f0';
ctx.font = 'bold 15px sans-serif';
ctx.textAlign = 'left';
ctx.textBaseline = 'alphabetic';
ctx.fillText('Backend Mix', 546, 202);

const slices = [
  { label: 'Canvas 2D', pct: 0.42, color: '#38bdf8' },
  { label: 'Three.js 3D', pct: 0.31, color: '#c084fc' },
  { label: 'Text / UI', pct: 0.17, color: '#34d399' },
  { label: 'Other', pct: 0.10, color: '#fbbf24' },
];
const dcx = 652;
const dcy = 296;
let angle = -Math.PI / 2;
slices.forEach((s) => {
  const span = s.pct * Math.PI * 2;
  ctx.strokeStyle = s.color;
  ctx.lineWidth = 24;
  ctx.lineCap = 'butt';
  ctx.beginPath();
  ctx.arc(dcx, dcy, 62, angle + 0.02, angle + span - 0.02);
  ctx.stroke();
  angle += span;
});

ctx.fillStyle = '#f8fafc';
ctx.font = 'bold 20px sans-serif';
ctx.textAlign = 'center';
ctx.textBaseline = 'middle';
ctx.fillText('100%', dcx, dcy - 6);
ctx.fillStyle = '#94a3b8';
ctx.font = '11px sans-serif';
ctx.fillText('Active', dcx, dcy + 14);

// Legend
slices.forEach((s, i) => {
  const lx = 550;
  const ly = 392 + i * 20;
  ctx.fillStyle = s.color;
  ctx.beginPath();
  ctx.roundRect(lx, ly - 5, 10, 10, 3);
  ctx.fill();
  ctx.fillStyle = '#cbd5e1';
  ctx.font = '12px sans-serif';
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';
  ctx.fillText(s.label, lx + 18, ly);
  ctx.fillStyle = '#94a3b8';
  ctx.textAlign = 'right';
  ctx.fillText(Math.round(s.pct * 100) + '%', 754, ly);
});

