const W = 800;
const H = 500;
const canvas = document.createElement('canvas');
canvas.width = W;
canvas.height = H;
canvas.style.width = W + 'px';
canvas.style.height = H + 'px';
document.body.appendChild(canvas);
const ctx = canvas.getContext('2d');

ctx.fillStyle = '#0b1120';
ctx.fillRect(0, 0, W, H);

// 1. Linear gradients: horizontal, diagonal, alpha fade
const lg1 = ctx.createLinearGradient(28, 28, 248, 28);
lg1.addColorStop(0, '#0ea5e9');
lg1.addColorStop(0.5, '#a855f7');
lg1.addColorStop(1, '#f43f5e');
ctx.fillStyle = lg1;
ctx.fillRect(28, 28, 220, 72);

const lg2 = ctx.createLinearGradient(28, 118, 248, 210);
lg2.addColorStop(0, '#facc15');
lg2.addColorStop(0.45, '#10b981');
lg2.addColorStop(1, 'rgba(14, 165, 233, 0.15)');
ctx.fillStyle = lg2;
ctx.fillRect(28, 118, 220, 92);

// 2. Radial gradients: centered glow & off-center 3D sphere
const rg1 = ctx.createRadialGradient(345, 118, 8, 345, 118, 82);
rg1.addColorStop(0, '#ffffff');
rg1.addColorStop(0.35, '#38bdf8');
rg1.addColorStop(0.75, '#4338ca');
rg1.addColorStop(1, '#0b1120');
ctx.fillStyle = rg1;
ctx.beginPath();
ctx.arc(345, 118, 82, 0, Math.PI * 2);
ctx.fill();

const rg2 = ctx.createRadialGradient(488, 88, 6, 515, 118, 78);
rg2.addColorStop(0, '#fef08a');
rg2.addColorStop(0.35, '#f97316');
rg2.addColorStop(0.85, '#991b1b');
rg2.addColorStop(1, '#450a0a');
ctx.fillStyle = rg2;
ctx.beginPath();
ctx.arc(515, 118, 78, 0, Math.PI * 2);
ctx.fill();

// 3. Conic gradient wheel
const cg = ctx.createConicGradient(-Math.PI / 2, 690, 118);
cg.addColorStop(0.0, '#ef4444');
cg.addColorStop(0.17, '#f59e0b');
cg.addColorStop(0.33, '#22c55e');
cg.addColorStop(0.50, '#06b6d4');
cg.addColorStop(0.67, '#6366f1');
cg.addColorStop(0.83, '#ec4899');
cg.addColorStop(1.0, '#ef4444');
ctx.fillStyle = cg;
ctx.beginPath();
ctx.arc(690, 118, 78, 0, Math.PI * 2);
ctx.fill();

// 4. CSS color formats swatch row
const swatches = [
  '#f80',
  '#22c55e',
  '#38bdf8aa',
  'rgb(244, 63, 94)',
  'rgba(168, 85, 247, 0.7)',
  'hsl(45, 95%, 55%)',
  'hsla(170, 80%, 45%, 0.8)',
  'cornflowerblue',
  'coral',
  'mediumspringgreen',
];
swatches.forEach((col, i) => {
  ctx.fillStyle = '#1e293b';
  ctx.fillRect(28 + i * 75, 236, 64, 48);
  ctx.fillStyle = col;
  ctx.fillRect(28 + i * 75, 236, 64, 48);
});

// 5. CanvasPattern: repeat, repeat-x, repeat-y, no-repeat, and setTransform
const tile = document.createElement('canvas');
tile.width = 24;
tile.height = 24;
const tctx = tile.getContext('2d');
tctx.fillStyle = '#1e293b';
tctx.fillRect(0, 0, 24, 24);
tctx.fillStyle = '#38bdf8';
tctx.fillRect(0, 0, 12, 12);
tctx.fillStyle = '#f472b6';
tctx.beginPath();
tctx.arc(18, 18, 5, 0, Math.PI * 2);
tctx.fill();

const modes = ['repeat', 'repeat-x', 'repeat-y', 'no-repeat'];
modes.forEach((mode, i) => {
  const x = 28 + i * 145;
  const y = 312;
  ctx.fillStyle = '#111827';
  ctx.fillRect(x, y, 130, 152);
  ctx.save();
  ctx.translate(x, y);
  ctx.fillStyle = ctx.createPattern(tile, mode);
  ctx.fillRect(0, 0, 130, 152);
  ctx.restore();
  ctx.strokeStyle = '#475569';
  ctx.lineWidth = 1.5;
  ctx.strokeRect(x, y, 130, 152);
});

// Pattern with DOMMatrix setTransform
const rotPat = ctx.createPattern(tile, 'repeat');
rotPat.setTransform(new DOMMatrix().rotate(25).scale(1.35));
ctx.save();
ctx.translate(612, 312);
ctx.fillStyle = rotPat;
ctx.fillRect(0, 0, 160, 152);
ctx.restore();
ctx.strokeStyle = '#94a3b8';
ctx.lineWidth = 1.5;
ctx.strokeRect(612, 312, 160, 152);

