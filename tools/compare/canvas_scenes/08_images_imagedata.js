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

// 1. Procedural ImageData gradient + putImageData (full and dirty-rect)
const img = ctx.createImageData(160, 120);
for (let y = 0; y < 120; y++) {
  for (let x = 0; x < 160; x++) {
    const idx = (y * 160 + x) * 4;
    img.data[idx] = Math.round((x / 159) * 255);
    img.data[idx + 1] = Math.round((y / 119) * 255);
    img.data[idx + 2] = Math.round(((159 - x) / 159) * 220);
    img.data[idx + 3] = 255;
  }
}
ctx.putImageData(img, 32, 32);

// Dirty-rect subset of the same ImageData placed on top of a dark card
ctx.fillStyle = '#1e293b';
ctx.fillRect(216, 32, 160, 120);
ctx.putImageData(img, 216, 32, 35, 25, 90, 70);

// 2. getImageData readback -> invert RGB -> putImageData
const readback = ctx.getImageData(32, 32, 160, 120);
for (let i = 0; i < readback.data.length; i += 4) {
  readback.data[i] = 255 - readback.data[i];
  readback.data[i + 1] = 255 - readback.data[i + 1];
  readback.data[i + 2] = 255 - readback.data[i + 2];
}
ctx.putImageData(readback, 400, 32);

// 3. 8x8 pixel-art sprite drawn onto OffscreenCanvas
const sprite = new OffscreenCanvas(8, 8);
const sctx = sprite.getContext('2d');
const art = [
  '..YYYY..',
  '.YYYYYY.',
  'YYKYYKYY',
  'YYYYYYYY',
  'YYRYYRYY',
  'YYRRRRYY',
  '.YYYYYY.',
  '..Y..Y..',
];
const palette = { Y: '#facc15', K: '#0f172a', R: '#ef4444' };
for (let y = 0; y < 8; y++) {
  for (let x = 0; x < 8; x++) {
    const ch = art[y][x];
    if (palette[ch]) {
      sctx.fillStyle = palette[ch];
      sctx.fillRect(x, y, 1, 1);
    }
  }
}

// Nearest-neighbor upscaling (imageSmoothingEnabled = false)
ctx.fillStyle = '#1e293b';
ctx.fillRect(584, 32, 180, 180);
ctx.save();
ctx.imageSmoothingEnabled = false;
ctx.drawImage(sprite, 594, 42, 160, 160);
ctx.restore();

// Smooth bilinear upscaling (imageSmoothingEnabled = true)
ctx.fillStyle = '#1e293b';
ctx.fillRect(584, 236, 180, 180);
ctx.save();
ctx.imageSmoothingEnabled = true;
ctx.drawImage(sprite, 594, 246, 160, 160);
ctx.restore();

// 4. Secondary HTML canvas drawn via 3-arg, 5-arg, and 9-arg drawImage
const src = document.createElement('canvas');
src.width = 160;
src.height = 120;
const srcCtx = src.getContext('2d');
const sg = srcCtx.createLinearGradient(0, 0, 160, 120);
sg.addColorStop(0, '#06b6d4');
sg.addColorStop(1, '#6366f1');
srcCtx.fillStyle = sg;
srcCtx.fillRect(0, 0, 160, 120);
srcCtx.fillStyle = '#fbbf24';
srcCtx.beginPath();
srcCtx.arc(80, 60, 38, 0, Math.PI * 2);
srcCtx.fill();
srcCtx.strokeStyle = '#ffffff';
srcCtx.lineWidth = 6;
srcCtx.strokeRect(10, 10, 140, 100);

// 3-arg (1:1)
ctx.drawImage(src, 32, 196);
// 5-arg (scaled + alpha + rotation)
ctx.save();
ctx.translate(290, 290);
ctx.rotate(-0.18);
ctx.globalAlpha = 0.85;
ctx.drawImage(src, -65, -48, 130, 96);
ctx.restore();
// 9-arg (center crop stretched)
ctx.drawImage(src, 40, 20, 80, 80, 396, 196, 152, 152);

// Bottom strip repeating cropped tiles
for (let i = 0; i < 6; i++) {
  ctx.drawImage(src, i * 20, 15, 60, 90, 32 + i * 88, 376, 76, 88);
}

