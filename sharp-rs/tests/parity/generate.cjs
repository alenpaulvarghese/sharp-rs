// Regenerates this directory's fixtures/, expected/ and manifest.tsv with Node's sharp.
//
//   npm install sharp@0.35.5
//   node generate.cjs
//
// The manifest holds what real sharp produced for every case, and parity.rs checks that
// sharp-rs produces the same. It is tied to the libvips that sharp bundles (8.18.7), so
// regenerate it with the sharp version that bundles the libvips sharp-rs pins.
//
// Pass --dump <dir> to also write sharp's output for every case as <dir>/<n>.png, which
// is how to look at a case that fails.
'use strict';
const fs = require('fs');
const path = require('path');
const sharp = require('sharp');

const here = __dirname;
const fixtures = path.join(here, 'fixtures');
const expected = path.join(here, 'expected');
const dumpIndex = process.argv.indexOf('--dump');
const dumpDir = dumpIndex > 0 ? process.argv[dumpIndex + 1] : null;

// The libvips sharp-rs pins; the expected values only hold for this one.
const EXPECTED_VIPS = '8.18.7';

// --- Inputs ---------------------------------------------------------------------------

// A small deterministic PRNG so regenerating the inputs gives the same bytes.
const prng = (seed) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

// Smooth gradients, a disc, stripes and noise: enough structure that a shifted crop, a
// wrong filter or a lost colour conversion changes many pixels. `saturated` pushes the
// colours to the edge of the gamut so a Display P3 profile makes a visible difference.
// With four channels, the right third is fully transparent with colour still in it.
const scene = (width, height, channels, { saturated = false, seed = 1 } = {}) => {
  const random = prng(seed);
  const pixels = Buffer.alloc(width * height * channels);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const o = (y * width + x) * channels;
      let r = (255 * x) / width;
      let g = (255 * y) / height;
      let b = 128 + 127 * Math.sin((x + 2 * y) / 9);
      const dx = x - width * 0.35;
      const dy = y - height * 0.6;
      if (dx * dx + dy * dy < (Math.min(width, height) / 4) ** 2) [r, g, b] = [255 - r, 255 - g, 255 - b];
      if (((x + y) >> 3) % 7 === 0) b = 255 - b;
      if (saturated) [r, g, b] = [r > 127 ? 255 : 0, g > 127 ? 255 : 0, b > 200 ? 255 : b / 4];
      const noise = random() * 12 - 6;
      const clamp = (v) => Math.max(0, Math.min(255, Math.round(v + noise)));
      if (channels <= 2) {
        pixels[o] = clamp(0.2126 * r + 0.7152 * g + 0.0722 * b);
      } else {
        pixels[o] = clamp(r);
        pixels[o + 1] = clamp(g);
        pixels[o + 2] = clamp(b);
      }
      if (channels === 2 || channels === 4) {
        pixels[o + channels - 1] = x < width / 3 ? 255 : x > (2 * width) / 3 ? 0 : Math.round((255 * y) / height);
      }
    }
  }
  return sharp(pixels, { raw: { width, height, channels } });
};

const inputs = {
  'rgb.png': () => scene(160, 120, 3).png(),
  'rgba.png': () => scene(160, 120, 4).png(),
  'small.png': () => scene(33, 17, 3).png(),
  'grey.png': () => scene(64, 48, 1).toColourspace('b-w').png(),
  'grey-alpha.png': () => scene(64, 48, 2).toColourspace('b-w').png(),
  'rgb16.png': () => scene(64, 48, 3).toColourspace('rgb16').png(),
  'rgba16.png': () => scene(64, 48, 4).toColourspace('rgb16').png(),
  'display-p3.png': () => scene(64, 48, 3, { saturated: true }).withIccProfile('p3').png(),
  'display-p3-16.png': () => scene(64, 48, 3, { saturated: true }).toColourspace('rgb16').withIccProfile('p3').png(),
  'photo.jpg': () => scene(320, 180, 3, { seed: 2 }).jpeg({ quality: 90 }),
  'cmyk.jpg': () => scene(80, 60, 3).toColourspace('cmyk').jpeg({ quality: 95 }),
  'odd.webp': () => scene(151, 101, 3, { seed: 3 }).webp({ quality: 90 }),
  'rgba.webp': () => scene(96, 64, 4, { seed: 4 }).webp({ quality: 90 }),
  'photo.avif': () => scene(64, 48, 3, { seed: 5 }).avif({ quality: 60 }),
  'animated.gif': async () => {
    const frame = (r) => sharp({ create: { width: 16, height: 16, channels: 3, background: { r, g: 40, b: 200 } } }).png().toBuffer();
    return sharp([await frame(255), await frame(0)], { join: { animated: true } }).gif();
  },
};
for (const orientation of [2, 3, 6, 8]) {
  inputs[`orientation-${orientation}.jpg`] = () =>
    scene(64, 40, 3, { seed: 10 + orientation }).jpeg({ quality: 95, chromaSubsampling: '4:4:4' }).withMetadata({ orientation });
}

// --- Cases ----------------------------------------------------------------------------
//
// An op is a ':'-separated token. The same list drives sharp here and sharp-rs in the test.
//   w:N h:N wh:W:H   resize        fit:NAME  we  bg:R:G:B:A   resize settings
//   extract:L:T:W:H  rot:DEG  flip  flop  orient
//   jpeg png webp avif   output format      q:N   quality

const cases = [];
const added = new Set();
const add = (group, input, ops, extra = {}) => {
  const key = [input, ...ops].join(' ');
  if (added.has(key)) return;
  added.add(key);
  cases.push({ group, input, ops, ...extra });
};

// Where sharp-rs knowingly differs from sharp in the last digits (same dimensions), the case is
// compared with sharp's actual pixels instead of a hash, allowing at most this much difference
// in 8-bit levels: the largest single sample and the mean over all samples. These are about
// twice what is seen, so that a change in either direction is noticed but a different
// architecture's rounding is not.
const TOLERANCES = {
  // JPEG and WebP are shrunk on load before a rotation by sharp-rs, but not by sharp, which
  // decodes at full size when anything turns the image before the resize.
  // JPEG shrunk by 2 or 4: seen up to 24 (mean 1.7).
  'shrink-through-rotation': { max: 40, mean: 4 },
  // WebP at any shrink, and JPEG shrunk by 6 or more, on an image of noise and stripes where the
  // two resamplers disagree most. Seen: up to 112 (mean 6.8). A wrong angle or flip, which
  // would be a mean of 50 or more, is far beyond.
  'shrink-through-rotation-strong': { max: 140, mean: 12 },
  // sharp resizes an EXIF-rotated image in its stored orientation and turns it afterwards,
  // sharp-rs turns first, so the two passes of the resize round in the other order.
  // Seen: up to 13 (mean 0.36).
  'resize-after-quarter-turn-orientation': { max: 26, mean: 0.8 },
  // 16-bit RGBA padded with a background: sharp ends one level darker. Seen: 1 (mean 0.19).
  'rgba16-background': { max: 2, mean: 1 },
};

// AVIF files from sharp-rs on Linux arm64 and x86-64 were up to 2% shorter than sharp's on macOS.
const AVIF_LENGTH_SLACK_PERCENT = 5;

const FITS = ['cover', 'contain', 'fill', 'inside', 'outside'];
// 320x180 JPEG shrinks by exactly 2 at 160x90, by 4 at 40x30 and by 8 at 20x10, so these hit
// every shrink-on-load factor, including the edge where libjpeg rounds.
const SIZES = [[100, 100], [200, 50], [50, 200], [1000, 700], [1, 1], [160, 90], [40, 30], [20, 10], [33, 17], [159, 119]];

for (const input of ['rgb.png', 'rgba.png', 'photo.jpg', 'odd.webp', 'small.png'])
  for (const fit of FITS)
    for (const [w, h] of SIZES) {
      add('fit', input, [`wh:${w}:${h}`, `fit:${fit}`]);
      add('fit', input, [`wh:${w}:${h}`, `fit:${fit}`, 'we']);
    }

for (const input of ['rgb.png', 'rgba.png', 'photo.jpg', 'odd.webp', 'grey.png', 'rgb16.png'])
  for (const n of [1, 10, 77, 160, 999]) {
    add('single-dimension', input, [`w:${n}`]);
    add('single-dimension', input, [`h:${n}`]);
    add('single-dimension', input, [`w:${n}`, 'fit:fill']);
    add('single-dimension', input, [`h:${n}`, 'fit:fill']);
    add('single-dimension', input, [`w:${n}`, 'we']);
  }

// bg alpha 0 over rgba input: sharp leaves the colour under the transparent padding as given
// (10,20,30), sharp-rs writes black. Compared with that colour zeroed.
const BACKGROUNDS = ['255:0:0:255', '0:255:0:128', '10:20:30:0', '255:255:255:255', '0:0:0:255'];
for (const input of ['rgb.png', 'rgba.png', 'grey.png', 'grey-alpha.png', 'rgb16.png', 'rgba16.png'])
  for (const bg of BACKGROUNDS) {
    // sharp pads grey+alpha with a semi-transparent background as white, because it unpremultiplies
    // the grey it never premultiplied; sharp-rs keeps the grey. Not compared.
    if (input === 'grey-alpha.png' && bg === '0:255:0:128') continue;
    const hasAlpha = input.startsWith('rgba') || input === 'grey-alpha.png';
    const knownDifference = hasAlpha && bg.endsWith(':0') ? { mode: 'alpha0' } : input === 'rgba16.png' ? { tolerance: 'rgba16-background' } : {};
    add('contain-background', input, ['wh:100:100', 'fit:contain', `bg:${bg}`], knownDifference);
    add('contain-background', input, ['wh:20:80', 'fit:contain', `bg:${bg}`], knownDifference);
  }
add('contain-background', 'photo.jpg', ['wh:100:100', 'fit:contain', 'bg:200:100:50:255']);
add('contain-background', 'odd.webp', ['wh:100:100', 'fit:contain', 'bg:200:100:50:128']);

for (const input of ['rgb.png', 'rgba.png', 'photo.jpg', 'odd.webp', 'cmyk.jpg', 'display-p3.png', 'rgb16.png', 'grey.png', 'grey-alpha.png', 'animated.gif', 'orientation-6.jpg'])
  for (const op of [null, 'flip', 'flop', 'rot:90', 'rot:180', 'rot:270']) add('transform', input, op ? [op] : []);
for (const input of ['rgb.png', 'rgba.png', 'grey.png'])
  for (const ops of [['flip', 'flop'], ['flop', 'rot:90'], ['flop', 'rot:180']]) add('transform', input, ops);
// sharp always flips before it rotates; sharp-rs runs in call order, so the equivalent for
// sharp's `.rotate(90).flip()` is `.flip().rotate(90)` here. Case ops are in sharp-rs order
// and `sharpOps` is what sharp is given.
add('transform', 'rgb.png', ['flip', 'rot:90'], { sharpOps: ['rot:90', 'flip'] });
add('transform', 'rgb.png', ['flop', 'rot:270'], { sharpOps: ['rot:270', 'flop'] });
add('transform', 'orientation-6.jpg', ['orient', 'flip', 'rot:90'], { sharpOps: ['orient', 'rot:90', 'flip'] });

// Rotating before the first resize is where sharp-rs shrinks on load through a quarter turn and
// sharp does not, so JPEG and WebP differ slightly (same size).
for (const input of ['photo.jpg', 'odd.webp']) {
  for (const [rot, size, fit] of [['rot:90', 'wh:40:30', 'cover'], ['rot:270', 'wh:20:10', 'inside'], ['rot:90', 'w:25', 'cover'], ['rot:180', 'wh:30:20', 'contain']])
    add('rotate-then-resize', input, [rot, size, `fit:${fit}`], { tolerance: 'shrink-through-rotation-strong' });
  for (const [rot, size, fit] of [['rot:90', 'wh:80:120', 'cover'], ['rot:270', 'wh:60:100', 'inside'], ['rot:180', 'wh:70:50', 'contain'], ['rot:90', 'w:60', 'fill']])
    add('rotate-then-resize', input, [rot, size, `fit:${fit}`], { tolerance: input.endsWith('.jpg') ? 'shrink-through-rotation' : 'shrink-through-rotation-strong' });
}
for (const input of ['rgb.png', 'rgba.png', 'photo.jpg', 'odd.webp']) {
  add('rotate-then-resize', input, ['w:50', 'rot:90']);
  add('rotate-then-resize', input, ['flip', 'w:50']);
  add('rotate-then-resize', input, ['flop', 'wh:50:30', 'fit:contain', 'bg:9:9:9:255']);
}
add('rotate-then-resize', 'rgb.png', ['rot:90', 'w:50']);
add('rotate-then-resize', 'rgba.png', ['rot:270', 'wh:50:30', 'fit:cover']);

for (const input of ['rgb.png', 'rgba.png', 'photo.jpg', 'odd.webp', 'grey.png']) {
  add('extract', input, ['extract:10:5:50:40']);
  add('extract', input, ['extract:0:0:1:1']);
  add('extract', input, ['extract:10:10:50:30', 'w:20']);
  add('extract', input, ['w:100', 'extract:5:5:20:10']);
  add('extract', input, ['wh:100:100', 'fit:contain', 'extract:0:0:100:50']);
  add('extract', input, ['extract:2:2:60:40', 'wh:40:40', 'fit:cover', 'extract:5:5:20:10']);
  add('extract', input, ['extract:5:5:40:40', 'rot:90']);
  add('extract', input, ['rot:90', 'extract:5:5:20:10']);
  // sharp extracts before it flips, wherever flip() is called.
  add('extract', input, ['extract:5:5:20:10', 'flip'], { sharpOps: ['flip', 'extract:5:5:20:10'] });
}

for (const orientation of [2, 3, 6, 8]) {
  const input = `orientation-${orientation}.jpg`;
  add('auto-orient', input, []);
  add('auto-orient', input, ['orient']);
  // Orientations 6 and 8 turn the image a quarter, which changes the order of the resize's passes.
  const turned = orientation === 6 || orientation === 8 ? { tolerance: 'resize-after-quarter-turn-orientation' } : {};
  add('auto-orient', input, ['orient', 'w:10'], turned);
  add('auto-orient', input, ['orient', 'wh:30:30', 'fit:cover'], turned);
  add('auto-orient', input, ['orient', 'wh:30:30', 'fit:contain', 'bg:255:0:0:255'], turned);
  add('auto-orient', input, ['w:10', 'orient'], turned);
}

for (const input of ['cmyk.jpg', 'display-p3.png', 'display-p3-16.png'])
  for (const ops of [[], ['w:20'], ['wh:50:20', 'fit:cover'], ['rot:90'], ['wh:100:100', 'fit:contain', 'bg:0:0:255:255']]) add('colour', input, ops);
for (const input of ['rgb16.png', 'rgba16.png', 'grey.png', 'grey-alpha.png'])
  for (const ops of [[], ['w:20'], ['wh:20:30', 'fit:cover'], ['wh:20:30', 'fit:fill'], ['wh:100:100', 'fit:inside']]) add('colour', input, ops);
for (const input of ['rgba.png', 'rgba.webp', 'grey-alpha.png', 'rgba16.png'])
  for (const ops of [['w:30'], ['wh:90:40', 'fit:fill'], ['wh:200:100', 'fit:cover'], ['w:30', 'flop']]) add('alpha', input, ops);
for (const input of ['photo.avif', 'animated.gif'])
  for (const ops of [[], ['w:8'], ['wh:20:10', 'fit:cover']]) add('format-inputs', input, ops);

// Encoded output. Pixel comparisons of the PNG output cannot see encoder settings, so these
// compare the encoded bytes themselves.
const encoded = [
  ['jpeg', null], ['jpeg', 40], ['jpeg', 95],
  ['webp', null], ['webp', 40], ['webp', 100],
  ['avif', null], ['avif', 30],
  ['png', null],
];
for (const input of ['photo.jpg', 'rgb.png', 'rgba.png', 'grey.png', 'rgb16.png'])
  for (const [format, quality] of encoded) {
    const ops = input === 'photo.jpg' ? ['wh:160:100', 'fit:cover'] : [];
    add('encode', input, [...ops, format, ...(quality ? [`q:${quality}`] : [])]);
  }
add('encode', 'cmyk.jpg', ['jpeg']);
add('encode', 'display-p3.png', ['jpeg']);
add('encode', 'display-p3.png', ['webp']);

// --- Running sharp --------------------------------------------------------------------

const FORMATS = ['jpeg', 'png', 'webp', 'avif'];

const build = (c) => {
  let pipeline = sharp(path.join(fixtures, c.input));
  let fit = 'cover';
  let withoutEnlargement = false;
  let background = { r: 0, g: 0, b: 0, alpha: 1 };
  let format = 'png';
  let quality = null;
  const ops = c.sharpOps || c.ops;
  for (const op of ops) {
    const a = op.split(':');
    if (a[0] === 'fit') fit = a[1];
    if (a[0] === 'we') withoutEnlargement = true;
    if (a[0] === 'bg') background = { r: +a[1], g: +a[2], b: +a[3], alpha: +a[4] / 255 };
    if (FORMATS.includes(a[0])) format = a[0];
    if (a[0] === 'q') quality = +a[1];
  }
  const settings = () => ({ fit, withoutEnlargement, background });
  for (const op of ops) {
    const a = op.split(':');
    const n = (i) => +a[i];
    switch (a[0]) {
      case 'orient': pipeline = pipeline.autoOrient(); break;
      case 'w': pipeline = pipeline.resize({ width: n(1), ...settings() }); break;
      case 'h': pipeline = pipeline.resize({ height: n(1), ...settings() }); break;
      case 'wh': pipeline = pipeline.resize({ width: n(1), height: n(2), ...settings() }); break;
      case 'extract': pipeline = pipeline.extract({ left: n(1), top: n(2), width: n(3), height: n(4) }); break;
      case 'rot': pipeline = pipeline.rotate(n(1)); break;
      case 'flip': pipeline = pipeline.flip(); break;
      case 'flop': pipeline = pipeline.flop(); break;
      case 'fit': case 'we': case 'bg': case 'q': break;
      default: if (!FORMATS.includes(a[0])) throw new Error(`unknown op ${op}`);
    }
  }
  return pipeline[format](quality ? { quality } : {});
};

// FNV-1a, 64 bit. Done in two 32-bit halves so it is quick and needs no BigInt.
const fnv = (bytes) => {
  let lo = 0x84222325;
  let hi = 0xcbf29ce4;
  for (let i = 0; i < bytes.length; i++) {
    lo = (lo ^ bytes[i]) >>> 0;
    const t = lo * 0x1b3;
    const carry = Math.floor(t / 4294967296);
    hi = (hi * 0x1b3 + carry + lo * 256) % 4294967296;
    lo = t % 4294967296;
  }
  return hi.toString(16).padStart(8, '0') + lo.toString(16).padStart(8, '0');
};

// Decodes sharp's PNG back to samples. 16-bit samples are hashed as little-endian u16, which
// is what parity.rs does after reading them out of the PNG.
const decode = async (png) => {
  const meta = await sharp(png).metadata();
  const sixteen = meta.depth === 'ushort';
  const { data, info } = await sharp(png).raw({ depth: sixteen ? 'ushort' : 'uchar' }).toBuffer({ resolveWithObject: true });
  return { width: info.width, height: info.height, channels: info.channels, depth: sixteen ? 16 : 8, bytes: data };
};

const zeroInvisibleColour = (image) => {
  const { bytes, channels, depth } = image;
  const bytesPerSample = depth / 8;
  const pixel = channels * bytesPerSample;
  const copy = Buffer.from(bytes);
  for (let o = 0; o < copy.length; o += pixel) {
    const alpha = bytesPerSample === 1 ? copy[o + pixel - 1] : copy.readUInt16LE(o + pixel - 2);
    if (alpha === 0) copy.fill(0, o, o + pixel - bytesPerSample);
  }
  return { ...image, bytes: copy };
};

(async () => {
  if (sharp.versions.vips !== EXPECTED_VIPS) {
    console.error(`sharp bundles libvips ${sharp.versions.vips}, but sharp-rs pins ${EXPECTED_VIPS}`);
    process.exit(1);
  }
  fs.mkdirSync(fixtures, { recursive: true });
  fs.rmSync(expected, { recursive: true, force: true });
  fs.mkdirSync(expected, { recursive: true });
  if (dumpDir) fs.mkdirSync(dumpDir, { recursive: true });

  for (const [name, make] of Object.entries(inputs)) await (await make()).toFile(path.join(fixtures, name));

  const lines = [
    '# Generated by generate.cjs from sharp ' + sharp.versions.sharp + ' (libvips ' + sharp.versions.vips + '). Do not edit.',
    '# px  group  input  ops  WxHxC@bits  hash  mode        mode: exact | alpha0 | tolerance:<file>:<max>:<mean>',
    '# enc group  input  ops  WxH  length  hash  mode     mode: exact | approx:<percent of length>',
  ];
  let tolerances = 0;
  for (const [index, c] of cases.entries()) {
    const key = [c.input, ...c.ops].join(' ');
    const output = await build(c).toBuffer().catch((error) => {
      throw new Error(`${key}: ${error.message}`);
    });
    const ops = c.ops.join(' ');
    if (FORMATS.some((f) => c.ops.includes(f))) {
      if (dumpDir) fs.writeFileSync(path.join(dumpDir, `${index}.${FORMATS.find((f) => c.ops.includes(f))}`), output);
      const { width, height } = await sharp(output).metadata();
      // The AVIF encoder (aom) does not give the same bytes on every architecture, only about
      // the same size, so its length is compared with some slack and its hash is not.
      const mode = c.ops.includes('avif') ? `approx:${AVIF_LENGTH_SLACK_PERCENT}` : 'exact';
      lines.push(['enc', c.group, c.input, ops, `${width}x${height}`, output.length, fnv(output), mode].join('\t'));
      continue;
    }
    if (dumpDir) fs.writeFileSync(path.join(dumpDir, `${index}.png`), output);
    let image = await decode(output);
    const mode = c.tolerance ? 'tolerance' : c.mode || 'exact';
    if (mode === 'alpha0') image = zeroInvisibleColour(image);
    let modeField = mode;
    if (mode === 'tolerance') {
      const file = `${String(tolerances++).padStart(2, '0')}.png`;
      fs.writeFileSync(path.join(expected, file), output);
      const { max, mean } = TOLERANCES[c.tolerance];
      modeField = `tolerance:${file}:${max}:${mean}`;
    }
    lines.push(['px', c.group, c.input, ops, `${image.width}x${image.height}x${image.channels}@${image.depth}`, fnv(image.bytes), modeField].join('\t'));
  }
  fs.writeFileSync(path.join(here, 'manifest.tsv'), lines.join('\n') + '\n');
  console.log(`${cases.length} cases`);
})();
