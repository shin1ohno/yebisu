// Boots the small Linux once in v86, waits until its agent is ready and saves
// the machine, so that the page starts from there instead of booting.
//   node make-state.mjs V86_BUILD_DIR WORK_DIR OUT_STATE
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import zlib from "node:zlib";

const [v86Dir, work, out] = process.argv.slice(2);
const { V86 } = await import(pathToFileURL(path.join(v86Dir, "libv86.mjs")));

const emulator = new V86({
  wasm_path: path.join(v86Dir, "v86.wasm"),
  bios: { url: path.join(work, "dl/seabios.bin") },
  vga_bios: { url: path.join(work, "dl/vgabios.bin") },
  bzimage: { url: path.join(work, "vmlinuz") },
  initrd: { url: path.join(work, "root.cpio.gz") },
  cmdline: "console=ttyS0 quiet mitigations=off nopti tsc=reliable random.trust_cpu=on nowatchdog",
  memory_size: 96 << 20,
  vga_memory_size: 1 << 20,
  virtio_console: true,
  disable_speaker: true,
  autostart: true,
});

const started = Date.now();
let log = "";
emulator.add_listener("serial0-output-byte", (byte) => {
  log += String.fromCharCode(byte);
});
const give_up = setTimeout(() => {
  console.error(`the machine did not become ready:\n${log}`);
  process.exit(1);
}, 240_000);

emulator.add_listener("virtio-console0-output-bytes", async (bytes) => {
  // The agent's first message is a state report named "ready".
  if (!new TextDecoder().decode(bytes).includes("ready")) return;
  clearTimeout(give_up);
  console.log(`ready after ${((Date.now() - started) / 1000).toFixed(1)} s`);
  await new Promise((resolve) => setTimeout(resolve, 1500));
  await emulator.stop();
  const state = new Uint8Array(await emulator.save_state());
  const packed = zlib.zstdCompressSync(state, {
    params: {
      [zlib.constants.ZSTD_c_compressionLevel]: 19,
      [zlib.constants.ZSTD_c_windowLog]: 23,
    },
  });
  fs.writeFileSync(out, packed);
  console.log(`state ${state.length} bytes, packed ${packed.length} bytes`);
  process.exit(0);
});
