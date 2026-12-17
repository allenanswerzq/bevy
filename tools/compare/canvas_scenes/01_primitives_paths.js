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

// 1. fillRect, strokeRect, clearRect, roundRect (uniform + per-corner + clamped)
ctx.fillStyle = '#38bdf8';
ctx.fillRect(28, 28, 120, 80);
ctx.clearRect(56, 48, 64, 40);
ctx.strokeStyle = '#f8fafc';
ctx.lineWidth = 3;
ctx.strokeRect(28, 28, 120, 80);

ctx.fillStyle = '#818cf8';
ctx.beginPath();
ctx.roundRect(172, 28, 130, 80, 18);
ctx.fill();

ctx.fillStyle = '#c084fc';
ctx.beginPath();
ctx.roundRect(326, 28, 130, 80, [4, 28, 14, 40]);
ctx.fill();
ctx.strokeStyle = '#f5d0fe';
ctx.lineWidth = 2;
ctx.stroke();

ctx.fillStyle = '#f472b6';
ctx.beginPath();
ctx.roundRect(480, 28, 130, 80, 999);
ctx.fill();

// 2. arc (CW & CCW), arcTo, ellipse
ctx.fillStyle = '#34d399';
ctx.beginPath();
ctx.arc(695, 68, 42, -Math.PI * 0.25, Math.PI * 1.1, false);
ctx.lineTo(695, 68);
ctx.closePath();
ctx.fill();

ctx.strokeStyle = '#fbbf24';
ctx.lineWidth = 5;
ctx.beginPath();
ctx.arc(695, 68, 52, 0.2, Math.PI * 1.4, true);
ctx.stroke();

// arcTo rounded triangle
ctx.fillStyle = '#fb7185';
ctx.beginPath();
ctx.moveTo(95, 145);
ctx.arcTo(165, 145, 130, 255, 22);
ctx.arcTo(130, 255, 35, 255, 22);
ctx.arcTo(35, 255, 95, 145, 22);
ctx.closePath();
ctx.fill();

// rotated ellipse + partial stroked ellipse
ctx.fillStyle = '#22d3ee';
ctx.beginPath();
ctx.ellipse(255, 200, 62, 32, Math.PI / 6, 0, Math.PI * 2);
ctx.fill();
ctx.strokeStyle = '#e0f2fe';
ctx.lineWidth = 3;
ctx.beginPath();
ctx.ellipse(255, 200, 74, 44, -Math.PI / 8, 0.3, Math.PI * 1.6);
ctx.stroke();

// 3. quadraticCurveTo and bezierCurveTo
ctx.strokeStyle = '#a3e635';
ctx.lineWidth = 5;
ctx.beginPath();
ctx.moveTo(360, 240);
ctx.quadraticCurveTo(430, 125, 500, 240);
ctx.stroke();

ctx.strokeStyle = '#fb923c';
ctx.lineWidth = 5;
ctx.beginPath();
ctx.moveTo(530, 240);
ctx.bezierCurveTo(560, 125, 670, 275, 745, 150);
ctx.stroke();

// 4. Fill rules: nonzero vs evenodd (concentric squares + 5-point star)
function drawStar(target, cx, cy, outerR, innerR) {
  for (let i = 0; i < 10; i++) {
    const r = i % 2 === 0 ? outerR : innerR;
    const a = -Math.PI / 2 + (i * Math.PI) / 5;
    const x = cx + Math.cos(a) * r;
    const y = cy + Math.sin(a) * r;
    if (i === 0) target.moveTo(x, y);
    else target.lineTo(x, y);
  }
  target.closePath();
}

function drawSelfIntersectingStar(target, cx, cy, r) {
  for (let i = 0; i < 5; i++) {
    const a = -Math.PI / 2 + ((i * 2) % 5) * ((Math.PI * 2) / 5);
    const x = cx + Math.cos(a) * r;
    const y = cy + Math.sin(a) * r;
    if (i === 0) target.moveTo(x, y);
    else target.lineTo(x, y);
  }
  target.closePath();
}

ctx.fillStyle = '#38bdf8';
ctx.beginPath();
ctx.rect(40, 305, 120, 120);
ctx.rect(70, 335, 60, 60);
ctx.fill('nonzero');

ctx.fillStyle = '#f43f5e';
ctx.beginPath();
ctx.rect(190, 305, 120, 120);
ctx.rect(220, 335, 60, 60);
ctx.fill('evenodd');

ctx.fillStyle = '#facc15';
ctx.beginPath();
drawSelfIntersectingStar(ctx, 390, 365, 58);
ctx.fill('nonzero');

ctx.fillStyle = '#2dd4bf';
ctx.beginPath();
drawSelfIntersectingStar(ctx, 515, 365, 58);
ctx.fill('evenodd');

// 5. Path2D: SVG path string + addPath with DOMMatrix
const svgHeart = new Path2D(
  'M 0 -22 C -14 -42 -44 -28 -44 -4 C -44 20 -16 36 0 50 C 16 36 44 20 44 -4 C 44 -28 14 -42 0 -22 Z'
);
const composed = new Path2D();
composed.addPath(svgHeart, new DOMMatrix().translate(640, 360).scale(0.85));
const badge = new Path2D();
drawStar(badge, 0, 0, 34, 15);
composed.addPath(badge, new DOMMatrix().translate(730, 365).rotate(18));

ctx.fillStyle = '#e879f9';
ctx.fill(composed);
ctx.strokeStyle = '#ffffff';
ctx.lineWidth = 2.5;
ctx.stroke(composed);

