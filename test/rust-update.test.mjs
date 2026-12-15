import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import extract from 'extract-zip';
import { packRust } from '../scripts/pack-rust.mjs';

const sha = data => createHash('sha256').update(data).digest('hex');
const desktop = 'ZentaoWidget.exe';
const mcp = 'zentao-mcp.exe';
const marker = 'rust-package.json';
const archive = 'ZentaoWidget-rust-win32-x64.zip';
const manifest = 'ZentaoWidget-rust-update.json';
const helper = fileURLToPath(new URL('../rust/desktop/src/update/apply.ps1', import.meta.url));

function temp(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'rust 更新-'));
  t.after(() => fs.promises.rm(root, { recursive: true, force: true, maxRetries: 10 }));
  return root;
}

function stubPe(byte) {
  const data = Buffer.alloc(128);
  data.write('MZ');
  data.writeUInt32LE(64, 60);
  data.write('PE', 64);
  data.writeUInt16LE(0x8664, 68);
  data.writeUInt16LE(0x20b, 88);
  data[127] = byte;
  return data;
}

test('packRust only packages the two release binaries and their identity in an isolated root', async t => {
  const root = temp(t);
  const dir = path.join(root, 'rust/desktop');
  const release = path.join(root, 'release');
  const widgetPath = path.join(dir, 'target/release', desktop);
  const mcpPath = path.join(root, 'rust/target/release', mcp);
  for (const folder of [path.dirname(widgetPath), path.dirname(mcpPath), release]) {
    fs.mkdirSync(folder, { recursive: true });
  }
  fs.writeFileSync(path.join(dir, 'Cargo.toml'), '[package]\r\nversion = "1.2.3"\r\n[dependencies]\r\nversion = "4.5.6"');
  fs.writeFileSync(path.join(release, 'untouched'), 'old');
  fs.writeFileSync(widgetPath, stubPe(1));
  fs.writeFileSync(mcpPath, stubPe(2));
  await packRust(root);
  const out = path.join(root, 'dist/rust');
  const dirOut = path.join(out, 'ZentaoWidget');
  const zip = fs.readFileSync(path.join(out, archive));
  const identity = { schemaVersion: 1, product: 'zentao-widget', runtime: 'tauri', version: '1.2.3', platform: 'win32', arch: 'x64' };
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(out, manifest))),
    { ...identity, size: zip.length, sha256: sha(zip), asset: archive });
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(dirOut, marker))),
    { ...identity, desktopSha256: sha(stubPe(1)), mcpSha256: sha(stubPe(2)) });
  const extracted = path.join(root, 'extracted');
  await extract(path.join(out, archive), { dir: extracted });
  assert.deepEqual(fs.readdirSync(extracted), ['ZentaoWidget']);
  for (const directory of [dirOut, path.join(extracted, 'ZentaoWidget')]) {
    assert.deepEqual(fs.readdirSync(directory).sort(), [desktop, marker, mcp].sort());
    for (const file of [desktop, marker, mcp]) {
      assert.deepEqual(fs.readFileSync(path.join(directory, file)), fs.readFileSync(path.join(dirOut, file)));
    }
  }
  fs.writeFileSync(widgetPath, stubPe(3));
  await packRust(root);
  assert.deepEqual(fs.readFileSync(path.join(dirOut, desktop)), stubPe(3));
  // A late output conflict must not leave a new EXE paired with the previous identity.
  const previousZip = fs.readFileSync(path.join(out, archive));
  fs.writeFileSync(widgetPath, stubPe(4));
  fs.renameSync(path.join(out, manifest), path.join(out, 'original.json'));
  fs.mkdirSync(path.join(out, manifest));
  await assert.rejects(packRust(root), /输出文件异常/);
  assert.deepEqual(fs.readFileSync(path.join(dirOut, desktop)), stubPe(3));
  assert.deepEqual(fs.readFileSync(path.join(out, archive)), previousZip);
  assert.equal(JSON.parse(fs.readFileSync(path.join(dirOut, marker))).desktopSha256, sha(stubPe(3)));
  fs.writeFileSync(path.join(dirOut, 'private.txt'), 'untouched');
  await assert.rejects(packRust(root), /其他文件/);
  assert.equal(fs.readFileSync(path.join(dirOut, 'private.txt'), 'utf8'), 'untouched');
  const invalid = stubPe(1);
  invalid.writeUInt16LE(0xaa64, 68);
  fs.writeFileSync(widgetPath, invalid);
  await assert.rejects(packRust(root), /Windows x64/);
  assert.equal(fs.readFileSync(path.join(release, 'untouched'), 'utf8'), 'old');
});

async function waitFor(file, child) {
  const deadline = Date.now() + 10000;
  while (!fs.existsSync(file)) {
    if (Date.now() > deadline || child?.exitCode != null) throw new Error(`Missing ${file}`);
    await delay(25);
  }
}

test('embedded PowerShell helper applies or rolls back only its own files', { skip: process.platform !== 'win32' }, async t => {
  const root = temp(t);
  const fixture = path.join(root, 'fixture.exe');
  execFileSync('rustc', [fileURLToPath(new URL('fixtures/rust-update-widget.rs', import.meta.url)), '-o', fixture], { windowsHide: true });
  for (const mode of ['new', 'exit', 'tampered']) {
    await t.test(mode, async t => {
      const dir = path.join(root, mode);
      const stage = path.join(dir, '.zentao-update-123abc');
      fs.mkdirSync(stage, { recursive: true });
      const original = fs.readFileSync(fixture);
      const changed = Buffer.concat([original, Buffer.from('new')]);
      fs.writeFileSync(path.join(dir, desktop), original);
      fs.writeFileSync(path.join(dir, mcp), 'old');
      fs.writeFileSync(path.join(dir, marker), 'previous');
      fs.writeFileSync(path.join(dir, 'user.txt'), 'keep');
      const pkg = JSON.stringify({ desktopSha256: sha(changed), mcpSha256: sha(mode) });
      fs.writeFileSync(path.join(stage, desktop), changed);
      fs.writeFileSync(path.join(stage, mcp), mode);
      fs.writeFileSync(path.join(stage, marker), pkg);
      const script = path.join(stage, 'apply.ps1');
      fs.copyFileSync(helper, script);
      const options = { cwd: dir, windowsHide: true, stdio: 'ignore' };
      const parent = spawn(path.join(dir, desktop), ['--parent'], options);
      t.after(() => { if (parent.exitCode == null) parent.kill(); });
      const log = path.join(dir, 'log');
      const child = spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', script], {
        ...options, env: { ...process.env, ZT_UPDATE_LOG: log, ZT_PARENT_PID: String(parent.pid), ZT_MARKER_HASH: sha(pkg) },
      });
      const completed = once(child, 'exit');
      try {
        await waitFor(path.join(stage, 'ready'), child);
        assert.equal(fs.readFileSync(path.join(dir, marker), 'utf8'), 'previous');
        if (mode === 'tampered') fs.writeFileSync(path.join(stage, mcp), 'altered');
        fs.writeFileSync(path.join(dir, 'exit-parent'), 'ok');
        const [code] = await completed;
        assert.equal(code, mode === 'new' ? 0 : 1);
        await waitFor(path.join(dir, mode === 'new' ? 'started-new' : 'started-old'));
        assert.equal(fs.existsSync(path.join(dir, 'started-altered')), false);
        assert.equal(fs.existsSync(stage), false);
        assert.equal(fs.readFileSync(path.join(dir, 'user.txt'), 'utf8'), 'keep');
        assert.equal(fs.readFileSync(path.join(dir, marker), 'utf8'), mode === 'new' ? pkg : 'previous');
        assert.equal(fs.readFileSync(path.join(dir, mcp), 'utf8'), mode === 'new' ? 'new' : 'old');
        assert.deepEqual(fs.readFileSync(path.join(dir, desktop)), mode === 'new' ? changed : original);
      } catch (e) {
        if (fs.existsSync(log)) t.diagnostic(fs.readFileSync(log, 'utf8'));
        throw e;
      }
    });
  }
});
