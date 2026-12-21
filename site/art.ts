// The page artwork is drawn once during the build. Integer coordinates,
// a fixed seed and nearest-neighbour scaling keep the pixels aligned.
import { crc32, deflateSync } from "node:zlib";

function u32(n: number) {
  const bytes = Buffer.alloc(4);
  bytes.writeUInt32BE(n);
  return bytes;
}

function chunk(name: string, data: Uint8Array) {
  const bytes = Buffer.concat([Buffer.from(name), data]);
  return Buffer.concat([u32(data.length), bytes, u32(crc32(bytes))]);
}

class Picture {
  data: Buffer;
  constructor(readonly w: number, readonly h: number) {
    this.data = Buffer.alloc((4 * w + 1) * h);
  }

  rect(x: number, y: number, w: number, h: number, rgb: number) {
    x = Math.floor(x);
    y = Math.floor(y);
    for (let row = Math.max(0, y); row < Math.min(this.h, y + h); row++) {
      for (let col = Math.max(0, x); col < Math.min(this.w, x + w); col++) {
        this.data.writeUInt32BE(rgb * 256 + 255, row * (this.w * 4 + 1) + 1 + col * 4);
      }
    }
  }

  png() {
    const header = Buffer.concat([u32(this.w), u32(this.h), Buffer.from([8, 6, 0, 0, 0])]);
    return Buffer.concat([
      Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
      chunk("IHDR", header),
      chunk("IDAT", deflateSync(this.data, { level: 9 })),
      chunk("IEND", Buffer.alloc(0)),
    ]);
  }
}

// A round puddle, also used on the tab icon and in the navigation bar.
const slime = [
  "          ########          ",
  "       ###++++++++###       ",
  "      #+++********+++#      ",
  "    ##++************++##    ",
  "   #++***WWWWW********++#   ",
  "   #+**WW**************+#   ",
  "  #+**WW****************+#  ",
  "  #+**W*****************+#  ",
  " #+**********************+# ",
  " #+****##********##******+# ",
  " #****#W##******#W##*****+# ",
  "#+****####******####*****++#",
  "#+****####******####*****++#",
  "#+*****##********##*****+++#",
  "#+**ppp****#**#****ppp**++=#",
  "#++*********##*********++==#",
  "#=++*****************+++===#",
  " #==+++***********++++====# ",
  "  #====+++++++++++======##  ",
  "   ###===============###    ",
  "      ###############       ",
];
const slimeColors: Record<string, number> = {
  "#": 0x10234c, "+": 0x30a0fe, "*": 0x5acaff, "=": 0x2670ef, W: 0xfaffff, p: 0xff91a6,
};

function drawSlime(p: Picture, x: number, y: number, scale: number) {
  for (const [row, line] of slime.entries()) {
    for (let i = 0; i < line.length; i++) {
      const c = slimeColors[line[i]];
      if (c) p.rect(x + i * scale, y + row * scale, scale, scale, c);
    }
  }
}

export function logo() {
  const image = new Picture(28, 21);
  drawSlime(image, 0, 0, 1);
  return image.png();
}

// Interpolate a stepped silhouette from a set of points on the horizon.
function profile(points: number[], x: number) {
  let i = 2;
  while (i < points.length - 2 && x > points[i]) i += 2;
  const t = (x - points[i - 2]) / (points[i] - points[i - 2]);
  return Math.round(points[i - 1] * (1 - t) + points[i + 1] * t);
}

export function landscape(compact = false) {
  const w = compact ? 292 : 680;
  const h = 126;
  const p = new Picture(w, h);
  let seed = 7281;
  function random(n: number) {
    seed = Math.imul(1664525, seed) + 1013904223 >>> 0;
    return Math.floor((seed / 4294967296) * n);
  }

  function pine(x: number, y: number, size: number, colors: number[]) {
    const top = y - size;
    p.rect(x, top, 1, size, colors[0]);
    for (let k = 2; k < size - 1; k++) {
      const tier = (k * 4 / size) % 1;
      const half = Math.max(0, Math.floor((k * 0.15 + tier * size * 0.086) + random(2) - 1));
      p.rect(x - half, top + k, 2 * half + 1, 1, colors[0]);
      if (colors[1] && k % 4 !== 0) {
        p.rect(x - half + 1, top + k, half + random(2), 1, colors[1]);
      }
    }
  }

  function ridge(points: number[], palette: number[], trees = 0) {
    let wobble = 0;
    for (let x = 0; x < w; x++) {
      const pos = x / (w - 1) * 100;
      if (random(3) === 0) wobble = Math.max(-2, Math.min(2, wobble + random(3) - 1));
      const y = profile(points, pos) + wobble;
      p.rect(x, y, 1, h - y, palette[0]);
      if (palette[1]) {
        const sun = profile(points, pos - 1.4) > profile(points, pos + 0.3);
        const shade = sun ? palette[1] : palette[2];
        const depth = Math.round(8 + 5 * Math.sin(x / 7) + 3 * Math.sin(x / 3)) + random(3);
        for (let j = 0; j < depth; j++) {
          p.rect(x - Math.floor(j * 0.58), y + j, 1, 1, shade);
        }
      }
      if (trees && random(4) === 0) pine(x, y + 3, 4 + random(trees), palette);
    }
  }

  // Snow lines, then five successively darker folds of the valley.
  ridge([0, 9, 9, 47, 16, 29, 20, 39, 25, 33, 30, 53, 37, 32, 41, 46, 46, 39, 52, 48, 57, 34, 63, 49, 71, 21, 74, 32, 80, 25, 86, 40, 92, 19, 97, 29, 100, 14],
    [0xb6ddfa, 0xd6efff, 0xc7e6ff]);
  ridge([0, 23, 8, 48, 14, 45, 20, 56, 27, 51, 34, 66, 41, 52, 46, 60, 50, 58, 59, 68, 69, 43, 76, 50, 85, 33, 89, 43, 100, 28],
    [0x95cdf6, 0xaddefd, 0x8fc7f3]);
  ridge([0, 40, 7, 56, 12, 58, 19, 68, 25, 60, 32, 71, 40, 65, 47, 72, 56, 75, 68, 61, 80, 66, 89, 54, 95, 56, 100, 46],
    [0x73b7ec], 5);
  ridge([0, 55, 10, 62, 21, 78, 29, 74, 38, 81, 49, 78, 57, 85, 66, 74, 80, 76, 93, 59, 100, 60],
    [0x589fd8], 6);
  ridge([0, 65, 8, 68, 17, 80, 30, 78, 43, 88, 53, 85, 60, 89, 71, 83, 81, 73, 91, 76, 100, 66],
    [0x3986bb], 7);

  const shore = 91;
  p.rect(0, shore, w, h - shore, 0x71d6f2);
  p.rect(0, shore, w, 2, 0xb6f2ff);
  p.rect(0, shore + 12, w, 24, 0x52c1ec);
  p.rect(0, shore + 23, w, 12, 0x40ace1);
  for (let i = 0; i < w * 0.56; i++) {
    const x = random(w);
    const light = Math.abs(x - w * 0.49) < w * 0.09;
    p.rect(x, shore + 2 + random(h - shore), 2 + random(14), 1,
      (light ? [0xeeffff, 0x9be8fa, 0xbdeefa] : [0x379ad5, 0xabeaff, 0x59b6df])[random(3)]);
  }

  // Narrow peninsulas preserve the central band of open water.
  for (const side of [0, 1]) {
    const length = w * (side ? 0.34 : 0.4);
    const edge = (u: number) => Math.round(side ? w - 1 - u : u);
    for (let j = 0; j < length; j++) {
      const x = edge(j);
      const f = j / length;
      const y = Math.floor(59 + 38 * f + Math.sin(j / 14) * (1 - f) * 6);
      p.rect(x, y, 1, 98 - y, 0x237997);
      if (random(4) === 0) pine(x, y + 6, 8 + random(11) * (1 - f), [0x237997, 0x3294a2]);
      p.rect(x, 97, 1, 2 + random(3), 0x499dd2);
      if (random(4) === 0) p.rect(x, 98 + random(8), 5, 1, 0x3094ce);
    }
    for (let j = 0; j < length * 0.84; j += 2 + random(4)) {
      const f = j / length;
      pine(edge(j), 104, 9 + Math.round((42 + random(17)) * (0.88 - f)), [0x175678, 0x1b7990]);
    }
    for (let j = 0; j < length * 0.89; j++) {
      const x = edge(j);
      p.rect(x, 101 - random(3), 1, 5, 0x195a73);
      if (random(3) === 0) p.rect(x, 105 + random(2), 5, 1, 0x2c8fc2);
    }
  }

  for (const [x, y, size] of [[0.01, 111, 100], [0.05, 99, 55], [0.895, 106, 36], [0.953, 103, 63], [0.996, 99, 92]]) {
    pine(Math.floor(x * w), y, size * (compact ? 0.66 : 1), [0x103f5c, 0x16647a]);
  }

  function ground(pos: number) {
    return profile([0, 88, 7, 98, 11, 96, 27, 96, 31, 99, 37, 108, 39, 109, 42, 130, 58, 132, 64, 117, 71, 116, 79, 106, 84, 106, 90, 100, 94, 102, 100, 95], pos);
  }
  for (let x = 0; x < w; x++) {
    const y = ground(x / w * 100);
    // Dark broken rock with a sunny rim, moss and small wildflowers.
    const rock = [0x193855, 0x23496a, 0x215377, 0x2b6683];
    p.rect(x, y, 1, h - y, rock[Math.floor(x / 5) % rock.length]);
    for (let j = 6; j < h - y; j += 3 + random(6)) {
      p.rect(x, y + j, 2 + random(4), 2 + random(4), rock[random(4)]);
    }
    p.rect(x, y, 1, 10 + random(8), 0x12576a);
    p.rect(x, y, 1, 8 + random(5), 0x168577);
    p.rect(x, y, 1, 4 + random(4), 0x39b87a);
    p.rect(x, y, 1, 2 + random(3), 0x7ddb70);
    p.rect(x, y, 1, 1 + random(2), 0xc8f27b);
    if (random(5) === 0) p.rect(x, y - random(3), 1, 3, 0x87d655);
    if (random(12) === 0 && y < h - 2) {
      const top = y - 3 - random(5);
      p.rect(x, top, 1, y - top, 0x249c6d);
      p.rect(x - 1, top + 2, 1, 1, 0x99e06b);
      p.rect(x - 1, top, 3, 1, 0xffbc36);
      p.rect(x, top - 1, 1, 2, random(2) ? 0xffed75 : 0xfffbec);
    }
  }
  return p.png();
}
