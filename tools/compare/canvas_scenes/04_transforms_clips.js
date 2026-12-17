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

// 1. Spiral of save/translate/rotate/scale
ctx.save();
ctx.translate(150, 145);
for (let i = 0; i < 16; i++) {
  ctx.save();
  ctx.rotate((i * Math.PI * 2) / 16);
  ctx.scale(1, 0.42);
  ctx.fillStyle = 'hsl(' + (i * 22) + ', 82%, 58%)';
  ctx.globalAlpha = 0.85;
  ctx.beginPath();
  ctx.arc(62, 0, 32, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}
ctx.restore();

// 2. Skew transform + negative scale mirror
ctx.save();
ctx.translate(330, 60);
ctx.transform(1, 0.18, -0.35, 1, 0, 0);
ctx.fillStyle = '#38bdf8';
ctx.fillRect(0, 0, 110, 70);
ctx.fillStyle = '#0f172a';
ctx.fillRect(14, 14, 30, 30);
ctx.restore();

ctx.save();
ctx.translate(585, 60);
ctx.scale(-1, 1);
ctx.fillStyle = '#f472b6';
ctx.fillRect(0, 0, 110, 70);
ctx.fillStyle = '#0f172a';
ctx.fillRect(14, 14, 30, 30);
ctx.restore();

// 3. DOMMatrix setTransform + resetTransform
const dm = new DOMMatrix().translate(680, 130).rotate(-24).scale(1.1, 0.75);
ctx.setTransform(dm);
ctx.fillStyle = '#facc15';
ctx.fillRect(-45, -35, 90, 70);
ctx.strokeStyle = '#ffffff';
ctx.lineWidth = 4;
ctx.strokeRect(-45, -35, 90, 70);
ctx.resetTransform();

// 4. Nested intersecting clips (rect + circle) and restore
ctx.save();
ctx.beginPath();
ctx.rect(45, 290, 170, 165);
ctx.clip();
ctx.fillStyle = '#1e293b';
ctx.fillRect(0, 250, 260, 250);

ctx.save();
ctx.beginPath();
ctx.arc(130, 372, 76, 0, Math.PI * 2);
ctx.clip();
for (let i = -8; i < 12; i++) {
  ctx.fillStyle = i % 2 === 0 ? '#38bdf8' : '#818cf8';
  ctx.save();
  ctx.translate(130, 372);
  ctx.rotate(Math.PI / 5);
  ctx.fillRect(i * 18, -110, 10, 220);
  ctx.restore();
}
ctx.restore();

// Inside outer rect clip, outside inner circle clip
ctx.strokeStyle = '#f8fafc';
ctx.lineWidth = 4;
ctx.strokeRect(52, 297, 156, 151);
ctx.restore();

// 5. Evenodd donut clip using Path2D
ctx.save();
const donut = new Path2D();
donut.arc(385, 372, 80, 0, Math.PI * 2);
donut.arc(385, 372, 34, 0, Math.PI * 2);
ctx.clip(donut, 'evenodd');

const g = ctx.createLinearGradient(305, 292, 465, 452);
g.addColorStop(0, '#34d399');
g.addColorStop(0.5, '#06b6d4');
g.addColorStop(1, '#a855f7');
ctx.fillStyle = g;
ctx.fillRect(295, 282, 180, 180);
ctx.restore();

// 6. Clipped rotated rounded rect + unclipped overlay after restore
ctx.save();
ctx.translate(625, 372);
ctx.rotate(0.22);
ctx.beginPath();
ctx.roundRect(-95, -62, 190, 124, 24);
ctx.clip();
ctx.fillStyle = '#f97316';
ctx.fillRect(-120, -90, 240, 180);
ctx.fillStyle = '#fef08a';
for (let x = -110; x <= 110; x += 26) {
  ctx.beginPath();
  ctx.arc(x, 0, 10, 0, Math.PI * 2);
  ctx.fill();
}
ctx.restore();

// Drawn after restore to verify clip stack popped cleanly
ctx.strokeStyle = '#f8fafc';
ctx.lineWidth = 3;
ctx.strokeRect(515, 290, 220, 164);

