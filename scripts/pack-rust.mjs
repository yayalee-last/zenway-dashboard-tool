// The CLI builds both binaries. packRust also accepts an isolated root for packaging tests.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pipeline } from 'node:stream/promises';
import { fileURLToPath } from 'node:url';

export const ZIP = 'ZentaoWidget-rust-win32-x64.zip';
export const MANIFEST = 'ZentaoWidget-rust-update.json';
const ROOT = 'ZentaoWidget';
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const json = value => Buffer.from(JSON.stringify(value, null, 2) + '\n');

function desktopVersion(root) {
  const toml = fs.readFileSync(path.join(root, 'rust/desktop/Cargo.toml'), 'utf8');
  const pkg = /^\[package\][ \t]*\r?\n([^[]*)/m.exec(toml)?.[1];
  const version = /^version\s*=\s*"(\d+\.\d+\.\d+)"\s*$/m.exec(pkg)?.[1];
  if (!version || version.split('.').some(n => String(Number(n)) !== n)) {
    throw new Error('rust/desktop/Cargo.toml 缺少有效的正式版本号');
  }
  return version;
}

function readBinary(file) {
  const stat = fs.lstatSync(file);
  if (!stat.isFile() || stat.size < 64 || stat.size > 128 * 1024 * 1024) {
    throw new Error(`无效的程序文件 ${file}`);
  }
  const bytes = fs.readFileSync(file);
  const pe = bytes.readUInt32LE(0x3c);
  if (bytes.readUInt16LE(0) !== 0x5a4d || pe < 64 || pe + 26 > bytes.length ||
      bytes.readUInt32LE(pe) !== 0x4550 || bytes.readUInt16LE(pe + 4) !== 0x8664 ||
      bytes.readUInt16LE(pe + 24) !== 0x20b) {
    throw new Error(`需要 Windows x64 程序 ${file}`);
  }
  return bytes;
}

function directory(parent, name) {
  const dir = path.join(parent, name);
  if (!fs.existsSync(dir)) fs.mkdirSync(dir);
  if (!fs.lstatSync(dir).isDirectory()) throw new Error(`输出路径必须是普通目录 ${dir}`);
  return dir;
}

export async function packRust(root) {
  const version = desktopVersion(root);
  const desktop = readBinary(path.join(root, 'rust/desktop/target/release/ZentaoWidget.exe'));
  const mcp = readBinary(path.join(root, 'rust/target/release/zentao-mcp.exe'));
  const identity = { schemaVersion: 1, product: 'zentao-widget', runtime: 'tauri', version,
    platform: 'win32', arch: 'x64' };
  const files = {
    'ZentaoWidget.exe': desktop,
    'zentao-mcp.exe': mcp,
    'rust-package.json': json({ ...identity, desktopSha256: sha256(desktop), mcpSha256: sha256(mcp) }),
  };

  const dist = directory(directory(root, 'dist'), 'rust');
  const out = directory(dist, ROOT);
  for (const file of fs.readdirSync(out)) {
    if (!Object.hasOwn(files, file) || !fs.lstatSync(path.join(out, file)).isFile()) {
      throw new Error(`运行目录中有其他文件，请先移走 ${path.join(out, file)}`);
    }
  }
  const stage = fs.mkdtempSync(path.join(dist, '.pack-'));
  let keepBackup = false;
  try {
    const { ZipArchive } = await import('archiver');
    const archive = new ZipArchive({ zlib: { level: 6 } });
    archive.on('warning', error => archive.destroy(error));
    for (const [name, data] of Object.entries(files)) {
      fs.writeFileSync(path.join(stage, name), data);
      archive.append(data, { name: `${ROOT}/${name}` });
    }
    const output = pipeline(archive, fs.createWriteStream(path.join(stage, ZIP)));
    await Promise.all([output, archive.finalize()]);
    const bytes = fs.readFileSync(path.join(stage, ZIP));
    if (bytes.length > 64 * 1024 * 1024) throw new Error('更新包超过客户端的 64 MiB 限制');
    const manifest = { ...identity, asset: ZIP, size: bytes.length, sha256: sha256(bytes) };
    fs.writeFileSync(path.join(stage, MANIFEST), json(manifest));
    // Never clear dist/ or include existing output files in the archive.
    const installed = [];
    try {
      for (const name of [...Object.keys(files), ZIP, MANIFEST]) {
        const target = path.join(Object.hasOwn(files, name) ? out : dist, name);
        const original = fs.existsSync(target);
        if (original && !fs.lstatSync(target).isFile()) throw new Error(`输出文件异常 ${target}`);
        // A connected MCP client can keep an unchanged executable locked on Windows.
        if (original && files[name]?.equals(fs.readFileSync(target))) continue;
        const backup = original ? path.join(stage, `${name}.bak`) : null;
        if (backup) fs.copyFileSync(target, backup);
        fs.renameSync(path.join(stage, name), target);
        installed.push({ target, backup });
      }
    } catch (error) {
      for (const { target, backup } of installed.reverse()) {
        try {
          if (backup) fs.renameSync(backup, target);
          else fs.unlinkSync(target);
        } catch (failure) {
          keepBackup = true;
          console.error(`恢复 ${target} 失败，备份保留在 ${stage}`, failure);
        }
      }
      throw error;
    }
    return manifest;
  } finally {
    if (!keepBackup) fs.rmSync(stage, { recursive: true, force: true });
  }
}

export async function buildAndPack(root) {
  const pkg = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'));
  if (desktopVersion(root) !== pkg.version) throw new Error('桌面版本与 package.json 不一致');
  for (const manifest of ['rust/Cargo.toml', 'rust/desktop/Cargo.toml']) {
    execFileSync('cargo', ['build', '--release', '--locked', '-j', '1', '--manifest-path', manifest],
      { cwd: root, stdio: 'inherit' });
  }
  return packRust(root);
}

const script = fileURLToPath(import.meta.url);
if (process.argv[1] && path.resolve(process.argv[1]) === script) {
  const result = await buildAndPack(path.resolve(path.dirname(script), '..'));
  console.log(`Rust v${result.version}  dist/rust/${ROOT}/  dist/rust/${ZIP}  dist/rust/${MANIFEST}`);
  console.log(`${result.size} bytes  SHA-256 ${result.sha256}`);
}
