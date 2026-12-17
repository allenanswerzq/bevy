const W = 800;
const H = 500;
const canvas = document.createElement('canvas');
canvas.width = W;
canvas.height = H;
canvas.style.width = W + 'px';
canvas.style.height = H + 'px';
document.body.appendChild(canvas);
const ctx = canvas.getContext('2d');

ctx.fillStyle = '#111827';
ctx.fillRect(0, 0, W, H);

// 1. Line widths (1 to 18px)
const widths = [1, 2, 4, 7, 11, 16];
widths.forEach((w, i) => {
  const y = 38 + i * 28;
  ctx.strokeStyle = '#38bdf8';
  ctx.lineWidth = w;
  ctx.lineCap = 'butt';
  ctx.beginPath();
  ctx.moveTo(36, y);
  ctx.lineTo(220, y);
  ctx.stroke();
});

// 2. Line caps with alignment guides
ctx.strokeStyle = 'rgba(248, 250, 252, 0.35)';
ctx.lineWidth = 1;
ctx.beginPath();
ctx.moveTo(290, 24);
ctx.lineTo(290, 194);
ctx.moveTo(470, 24);
ctx.lineTo(470, 194);
ctx.stroke();

const caps = ['butt', 'round', 'square'];
const capColors = ['#f472b6', '#34d399', '#fbbf24'];
caps.forEach((cap, i) => {
  const y = 52 + i * 54;
  ctx.strokeStyle = capColors[i];
  ctx.lineWidth = 22;
  ctx.lineCap = cap;
  ctx.beginPath();
  ctx.moveTo(290, y);
  ctx.lineTo(470, y);
  ctx.stroke();
});

// 3. Line joins: miter, round, bevel
const joins = ['miter', 'round', 'bevel'];
const joinColors = ['#818cf8', '#22d3ee', '#fb923c'];
joins.forEach((join, i) => {
  const ox = 540 + i * 82;
  ctx.strokeStyle = joinColors[i];
  ctx.lineWidth = 16;
  ctx.lineCap = 'butt';
  ctx.lineJoin = join;
  ctx.miterLimit = 10;
  ctx.beginPath();
  ctx.moveTo(ox, 170);
  ctx.lineTo(ox + 34, 42);
  ctx.lineTo(ox + 68, 170);
  ctx.stroke();
});

// 4. Miter limit comparison on sharp zigzag (miterLimit 2 vs 10)
[2, 10].forEach((limit, row) => {
  const baseY = 240 + row * 95;
  ctx.strokeStyle = row === 0 ? '#f43f5e' : '#a3e635';
  ctx.lineWidth = 10;
  ctx.lineJoin = 'miter';
  ctx.lineCap = 'butt';
  ctx.miterLimit = limit;
  ctx.beginPath();
  for (let i = 0; i < 6; i++) {
    const x = 44 + i * 48;
    const y = i % 2 === 0 ? baseY + 55 : baseY;
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.stroke();
});

// 5. Line dashes & dash offsets (even, compound, odd-length auto-repeat)
const dashConfigs = [
  { dash: [18, 10], offset: 0, color: '#38bdf8', cap: 'butt' },
  { dash: [18, 10], offset: 14, color: '#818cf8', cap: 'butt' },
  { dash: [24, 8, 6, 8], offset: 0, color: '#c084fc', cap: 'round' },
  { dash: [14, 6, 4], offset: 8, color: '#f472b6', cap: 'square' },
  { dash: [1, 14], offset: 0, color: '#fbbf24', cap: 'round' },
];

dashConfigs.forEach((cfg, i) => {
  const y = 248 + i * 42;
  ctx.save();
  ctx.strokeStyle = cfg.color;
  ctx.lineWidth = 8;
  ctx.lineCap = cfg.cap;
  ctx.setLineDash(cfg.dash);
  ctx.lineDashOffset = cfg.offset;
  ctx.beginPath();
  ctx.moveTo(350, y);
  ctx.lineTo(756, y);
  ctx.stroke();
  ctx.restore();
});

// 6. Dashed closed curve + non-uniform scaled stroke
ctx.save();
ctx.strokeStyle = '#2dd4bf';
ctx.lineWidth = 6;
ctx.lineCap = 'round';
ctx.setLineDash([16, 12]);
ctx.beginPath();
ctx.arc(165, 435, 42, 0, Math.PI * 2);
ctx.stroke();
ctx.restore();

ctx.save();
ctx.translate(540, 445);
ctx.scale(2.4, 0.75);
ctx.strokeStyle = '#fb7185';
ctx.lineWidth = 10;
ctx.beginPath();
ctx.arc(0, 0, 36, 0, Math.PI * 2);
ctx.stroke();
ctx.restore();

