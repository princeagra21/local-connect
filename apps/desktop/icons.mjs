import sharp from "sharp";
import ico from "png-to-ico";
import { writeFile } from "node:fs/promises";
const dir = "src-tauri/icons/";
const files = [];
for (const n of [16, 32, 48, 64, 128, 256]) {
  const path = dir + n + "x" + n + ".png";
  await sharp(dir + "icon.svg", { density: 288 })
    .resize(n)
    .png()
    .toFile(path);
  files.push(path);
}
await writeFile(dir + "icon.ico", await ico(files));
