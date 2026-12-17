const W = 800;
const H = 500;
const canvas = document.createElement('canvas');
canvas.width = W;
canvas.height = H;
canvas.style.width = W + 'px';
canvas.style.height = H + 'px';
document.body.appendChild(canvas);
const ctx = canvas.getContext('2d');

ctx.fillStyle = '#e2e8f0';
ctx.fillRect(0, 0, W, H);

// 1. Top row: shadows on filled rect, rounded rect, stroked ring, translucent shape
const shadowSpecs = [
  { blur: 0, ox: 10, oy: 10, color: 'rgba(15, 23, 42, 0.55)' },
  { blur: 10, ox: 8, oy: 12, color: 'rgba(15, 23, 42, 0.5)' },
  { blur: 22, ox: 0, oy: 10, color: 'rgba(59, 130, 246, 0.7)' },
  { blur: 14, ox: -8, oy: 8, color: 'rgba(239, 68, 68, 0.65)' },
];

shadowSpecs.forEach((s, i) => {
  const x = 44 + i * 188;
  ctx.save();
  ctx.shadowColor = s.color;
  ctx.shadowBlur = s.blur;
  ctx.shadowOffsetX = s.ox;
  ctx.shadowOffsetY = s.oy;
  if (i === 0) {
    ctx.fillStyle = '#0ea5e9';
    ctx.fillRect(x, 42, 128, 92);
  } else if (i === 1) {
    ctx.fillStyle = '#8b5cf6';
    ctx.beginPath();
    ctx.roundRect(x, 42, 128, 92, 22);
    ctx.fill();
  } else if (i === 2) {
    ctx.strokeStyle = '#1d4ed8';
    ctx.lineWidth = 14;
    ctx.beginPath();
    ctx.arc(x + 64, 88, 42, 0, Math.PI * 2);
    ctx.stroke();
  } else {
    ctx.fillStyle = 'rgba(244, 63, 94, 0.75)';
    ctx.beginPath();
    ctx.moveTo(x + 64, 34);
    ctx.lineTo(x + 126, 134);
    ctx.lineTo(x + 2, 134);
    ctx.closePath();
    ctx.fill();
  }
  ctx.restore();
});

// 2. Bottom two rows: CSS ctx.filter on identical colorful badge tiles
const badge = document.createElement('canvas');
badge.width = 120;
badge.height = 110;
const bctx = badge.getContext('2d');
const bg = bctx.createLinearGradient(0, 0, 120, 110);
bg.addColorStop(0, '#0ea5e9');
bg.addColorStop(0.5, '#a855f7');
bg.addColorStop(1, '#f43f5e');
bctx.fillStyle = bg;
bctx.beginPath();
bctx.roundRect(8, 8, 104, 94, 16);
bctx.fill();
bctx.fillStyle = '#facc15';
bctx.beginPath();
bctx.arc(42, 46, 22, 0, Math.PI * 2);
bctx.fill();
bctx.fillStyle = '#22c55e';
bctx.fillRect(62, 44, 36, 40);
bctx.strokeStyle = '#ffffff';
bctx.lineWidth = 4;
bctx.strokeRect(22, 22, 76, 66);

const filters = [
  'none',
  'blur(4px)',
  'brightness(1.45)',
  'contrast(1.9)',
  'grayscale(1)',
  'sepia(1)',
  'saturate(2.4)',
  'invert(1)',
  'hue-rotate(120deg)',
  'opacity(0.45)',
];

filters.forEach((f, idx) => {
  const col = idx % 5;
  const row = Math.floor(idx / 5);
  const x = 36 + col * 148;
  const y = 205 + row * 142;

  ctx.save();
  ctx.fillStyle = '#cbd5e1';
  ctx.fillRect(x, y, 120, 110);
  ctx.filter = f;
  ctx.drawImage(badge, x, y);
  ctx.restore();
});

