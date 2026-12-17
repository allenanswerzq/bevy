// Tests multiple positioned HTML <canvas> elements with CSS left/top/width/height,
// zIndex ordering, opacity compositing, and 2x HiDPI backing-store scaling.
document.body.style.backgroundColor = '#0b1120';

function makeLayer({ left, top, width, height, scale = 1, zIndex = 0, opacity = 1 }) {
  const c = document.createElement('canvas');
  c.width = Math.round(width * scale);
  c.height = Math.round(height * scale);
  c.style.position = 'absolute';
  c.style.left = left + 'px';
  c.style.top = top + 'px';
  c.style.width = width + 'px';
  c.style.height = height + 'px';
  c.style.zIndex = String(zIndex);
  c.style.opacity = String(opacity);
  document.body.appendChild(c);
  const ctx = c.getContext('2d');
  if (scale !== 1) ctx.scale(scale, scale);
  return ctx;
}

// Layer 0: full-viewport subtle grid backdrop
const bg = makeLayer({ left: 0, top: 0, width: 800, height: 500, zIndex: 0 });
bg.fillStyle = '#0f172a';
bg.fillRect(0, 0, 800, 500);
bg.strokeStyle = 'rgba(148, 163, 184, 0.14)';
bg.lineWidth = 1;
for (let x = 0; x <= 800; x += 40) {
  bg.beginPath();
  bg.moveTo(x, 0);
  bg.lineTo(x, 500);
  bg.stroke();
}
for (let y = 0; y <= 500; y += 40) {
  bg.beginPath();
  bg.moveTo(0, y);
  bg.lineTo(800, y);
  bg.stroke();
}

// Layer 2 added BEFORE Layer 1 to verify zIndex wins over DOM order
const topCard = makeLayer({ left: 210, top: 130, width: 280, height: 220, zIndex: 3, opacity: 0.85 });
const tg = topCard.createLinearGradient(0, 0, 280, 220);
tg.addColorStop(0, '#ec4899');
tg.addColorStop(1, '#8b5cf6');
topCard.fillStyle = tg;
topCard.beginPath();
topCard.roundRect(0, 0, 280, 220, 20);
topCard.fill();
topCard.strokeStyle = '#ffffff';
topCard.lineWidth = 4;
topCard.beginPath();
topCard.arc(140, 110, 62, 0, Math.PI * 2);
topCard.stroke();

// Layer 1 behind Layer 2
const lowerCard = makeLayer({ left: 60, top: 60, width: 280, height: 220, zIndex: 1, opacity: 1 });
lowerCard.fillStyle = '#0ea5e9';
lowerCard.beginPath();
lowerCard.roundRect(0, 0, 280, 220, 20);
lowerCard.fill();
lowerCard.fillStyle = '#e0f2fe';
for (let i = 0; i < 4; i++) {
  lowerCard.fillRect(24, 28 + i * 44, 160, 22);
}

// Layer 3: 2x HiDPI canvas on the right side
const hidpi = makeLayer({ left: 460, top: 80, width: 290, height: 320, scale: 2, zIndex: 2, opacity: 0.95 });
hidpi.fillStyle = '#1e293b';
hidpi.beginPath();
hidpi.roundRect(0, 0, 290, 320, 18);
hidpi.fill();
hidpi.strokeStyle = '#38bdf8';
hidpi.lineWidth = 2;
hidpi.beginPath();
hidpi.roundRect(1, 1, 288, 318, 18);
hidpi.stroke();

// Crisp 2x spirograph inside HiDPI canvas
hidpi.save();
hidpi.translate(145, 160);
hidpi.strokeStyle = '#fbbf24';
hidpi.lineWidth = 1.5;
hidpi.beginPath();
for (let i = 0; i <= 360; i++) {
  const t = (i / 360) * Math.PI * 2 * 5;
  const r = 45 + 65 * Math.cos(3 * t / 5);
  const x = Math.cos(t) * r;
  const y = Math.sin(t) * r;
  if (i === 0) hidpi.moveTo(x, y);
  else hidpi.lineTo(x, y);
}
hidpi.stroke();
hidpi.restore();

