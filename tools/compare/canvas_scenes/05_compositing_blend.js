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

const modes = [
  'source-over', 'source-in', 'source-out', 'source-atop',
  'destination-over', 'destination-in', 'destination-out', 'destination-atop',
  'lighter', 'copy', 'xor', 'multiply',
  'screen', 'overlay', 'darken', 'lighten',
  'color-dodge', 'color-burn', 'hard-light', 'soft-light',
  'difference', 'exclusion', 'hue', 'saturation',
];

const tile = document.createElement('canvas');
tile.width = 112;
tile.height = 104;
const tctx = tile.getContext('2d');

const cols = 6;
const cellW = 124;
const cellH = 114;
const startX = 28;
const startY = 22;

modes.forEach((mode, idx) => {
  const col = idx % cols;
  const row = Math.floor(idx / cols);
  const x = startX + col * cellW;
  const y = startY + row * cellH;

  // Checkerboard cell backdrop so alpha compositing results are clearly visible
  for (let cy = 0; cy < 104; cy += 13) {
    for (let cx = 0; cx < 112; cx += 14) {
      ctx.fillStyle = ((cx / 14 + cy / 13) % 2 === 0) ? '#1f2937' : '#334155';
      ctx.fillRect(x + cx, y + cy, 14, 13);
    }
  }

  // Render isolated pair into scratch canvas
  tctx.globalCompositeOperation = 'source-over';
  tctx.globalAlpha = 1;
  tctx.clearRect(0, 0, tile.width, tile.height);

  // Destination circle (blue)
  tctx.fillStyle = 'rgba(56, 189, 248, 0.9)';
  tctx.beginPath();
  tctx.arc(42, 46, 30, 0, Math.PI * 2);
  tctx.fill();

  // Source circle (pink/amber) composited with target mode
  tctx.globalCompositeOperation = mode;
  tctx.fillStyle = 'rgba(244, 63, 94, 0.9)';
  tctx.beginPath();
  tctx.arc(70, 60, 30, 0, Math.PI * 2);
  tctx.fill();

  ctx.drawImage(tile, x, y);
  ctx.strokeStyle = '#475569';
  ctx.lineWidth = 1;
  ctx.strokeRect(x, y, 112, 104);
});

