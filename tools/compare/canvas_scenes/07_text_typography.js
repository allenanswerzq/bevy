const W = 800;
const H = 500;
const canvas = document.createElement('canvas');
canvas.width = W;
canvas.height = H;
canvas.style.width = W + 'px';
canvas.style.height = H + 'px';
document.body.appendChild(canvas);
const ctx = canvas.getContext('2d');

ctx.fillStyle = '#0f172a';
ctx.fillRect(0, 0, W, H);

// 1. All 6 textBaseline values on a shared reference line
const baseLineY = 92;
ctx.strokeStyle = '#ef4444';
ctx.lineWidth = 1;
ctx.beginPath();
ctx.moveTo(24, baseLineY);
ctx.lineTo(776, baseLineY);
ctx.stroke();

const baselines = ['top', 'hanging', 'middle', 'alphabetic', 'ideographic', 'bottom'];
ctx.font = '24px sans-serif';
ctx.fillStyle = '#f8fafc';
ctx.textAlign = 'left';
baselines.forEach((bl, i) => {
  ctx.textBaseline = bl;
  ctx.fillText(bl, 28 + i * 124, baseLineY);
});

// 2. All 5 textAlign values along a shared vertical axis
const alignX = 205;
ctx.strokeStyle = '#38bdf8';
ctx.lineWidth = 1;
ctx.beginPath();
ctx.moveTo(alignX, 155);
ctx.lineTo(alignX, 340);
ctx.stroke();

const aligns = ['left', 'center', 'right', 'start', 'end'];
ctx.font = '20px sans-serif';
ctx.textBaseline = 'middle';
aligns.forEach((al, i) => {
  ctx.textAlign = al;
  ctx.fillStyle = '#e2e8f0';
  ctx.fillText('align:' + al, alignX, 175 + i * 36);
});

// 3. Font styles, weights, families, and strokeText
const styles = [
  '16px sans-serif',
  'bold 20px sans-serif',
  'italic 20px serif',
  'bold italic 20px sans-serif',
  '18px monospace',
];
ctx.textAlign = 'left';
ctx.textBaseline = 'alphabetic';
styles.forEach((f, i) => {
  ctx.font = f;
  ctx.fillStyle = '#cbd5e1';
  ctx.fillText('The quick brown fox 0123', 420, 182 + i * 34);
});

// 4. Gradient filled + stroked large display text
const grad = ctx.createLinearGradient(32, 360, 420, 420);
grad.addColorStop(0, '#38bdf8');
grad.addColorStop(0.5, '#c084fc');
grad.addColorStop(1, '#fb7185');
ctx.font = 'bold 44px sans-serif';
ctx.textAlign = 'left';
ctx.textBaseline = 'alphabetic';
ctx.fillStyle = grad;
ctx.fillText('Canvas 2D', 32, 412);
ctx.strokeStyle = '#f8fafc';
ctx.lineWidth = 1.5;
ctx.strokeText('Canvas 2D', 32, 412);

// 5. maxWidth horizontal compression
ctx.font = '24px sans-serif';
ctx.fillStyle = '#fbbf24';
ctx.strokeStyle = 'rgba(251, 191, 36, 0.45)';
ctx.lineWidth = 1;
ctx.strokeRect(32, 434, 240, 34);
ctx.textBaseline = 'middle';
ctx.fillText('Compressed with maxWidth=240px', 32, 451, 240);

// 6. measureText box + letterSpacing
ctx.save();
ctx.font = '22px sans-serif';
ctx.textAlign = 'left';
ctx.textBaseline = 'alphabetic';
const sample = 'Measured Width';
const m = ctx.measureText(sample);
ctx.strokeStyle = '#34d399';
ctx.lineWidth = 1.5;
ctx.strokeRect(420, 384 - 22, m.width, 28);
ctx.fillStyle = '#34d399';
ctx.fillText(sample, 420, 384);

ctx.letterSpacing = '4px';
ctx.fillStyle = '#93c5fd';
ctx.fillText('SPACED LETTERS', 420, 444);
ctx.restore();

