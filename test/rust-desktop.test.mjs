// Exercise the packaged programs using loopback data and a temporary WebView2 profile.
import assert from 'node:assert/strict';
import { spawn, execFile } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { promisify } from 'node:util';

const folder = resolve(process.env.ZENTAO_RUST_DIR || 'dist/rust/ZentaoWidget');
const windows = process.platform === 'win32';

async function fixture(t, displayMode = 'panel') {
  const home = await mkdtemp(join(tmpdir(), 'zt-portable-'));
  const task = { id: 7, name: 'fixture-task', assignedTo: 'fixture', status: 'wait', pri: 1, left: 3.5,
    desc: '<b>fixture-description</b>', files: [{ id: 93, title: 'sample.txt', size: 5 }] };
  const bug = { id: 9, title: 'fixture-bug', assignedTo: 'fixture', status: 'active', pri: 2, steps: 'fixture-steps',
    actions: [{ action: 'commented', comment: '<p>[视频</p>', files: { 94: { id: '94', title: 'comment.mp4', size: 5 } } }] };
  const state = { task, bug, writes: 0, downloads: 0, commentDownloads: 0, partial: false };
  const share = { id: 31, task: 10, account: 'fixture', left: 11, status: 'wait' };
  const team = { id: 10, name: 'fixture-team', mode: 'multi', status: 'wait', pri: 3, left: 22,
    assignedTo: null, operateMenu: ['start', 'finish'], team: [{ ...share, id: 32, account: 'other' }, share] };
  const tasks = displayMode === 'ball' ? [task, { ...task, id: 8, name: 'extra' }, team] : [task];
  const server = createServer(async (req, res) => {
    const path = req.url.split('?')[0].replace(/^\/api.php\/v1\//, '');
    const send = data => res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(data));
    if (path === 'tokens' && req.method === 'POST') return send({ token: 'local-only' });
    if (req.headers.token !== 'local-only') return res.writeHead(401).end();
    if (path === 'tasks/7/start' && req.method === 'POST') {
      let bytes = '';
      for await (const chunk of req) bytes += chunk;
      state.writes++;
      if (JSON.parse(bytes).assignedTo !== task.assignedTo) return res.writeHead(400).end();
      task.status = 'doing';
      return send({});
    }
    if (path === 'tasks/10/finish' && req.method === 'POST') {
      let bytes = '';
      for await (const chunk of req) bytes += chunk;
      state.writes++;
      const body = JSON.parse(bytes);
      if (body.currentConsumed !== 11 || body.left !== 0 || 'assignedTo' in body) return res.writeHead(400).end();
      team.status = 'doing';
      Object.assign(share, { status: 'done', left: 0, consumed: 11 });
      return send({});
    }
    if (req.method !== 'GET') return res.writeHead(405).end();
    switch (path) {
      case 'tasks': return send({ total: tasks.length, tasks });
      case 'tasks/10': return send(team);
      case 'tasks/7': return send(task);
      case 'executions': return send({ total: 0, executions: [] });
      case 'products': return state.partial ? res.writeHead(503).end() : send({ total: 1, products: [{ id: 3 }] });
      case 'products/3/bugs': return send({ total: 1, bugs: [bug] });
      case 'bugs/9': return send(bug);
      case 'files/93': state.downloads++; return res.writeHead(200, { 'content-type': 'text/plain', 'content-disposition': 'attachment; filename="sample.txt"' }).end('hello');
      case 'files/94': state.commentDownloads++; return res.writeHead(200, { 'content-disposition': 'attachment' }).end('video');
      default: return res.writeHead(404).end();
    }
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const config = join(home, 'config.json');
  await writeFile(config, JSON.stringify({ account: 'fixture', password: 'test-secret', displayMode,
    autoUpdate: false, ...(displayMode === 'ball' ? { previewMode: 'all' } : { showTopThree: false }), baseUrl: `http://127.0.0.1:${server.address().port}` }));
  const env = { ...process.env, ZENTAO_WIDGET_HOME: home, ZENTAO_MCP_CONFIG: config,
    ZENTAO_MCP_ALLOW_WRITE: '0', NO_PROXY: '*', APPDATA: home, LOCALAPPDATA: home,
    WEBVIEW2_USER_DATA_FOLDER: join(home, 'webview') };
  t.after(async () => {
    if (state.proc?.exitCode === null) {
      const exit = once(state.proc, 'exit');
      state.proc.kill();
      await exit;
    }
    server.closeAllConnections();
    server.close();
    await rm(home, { recursive: true, force: true, maxRetries: 10, retryDelay: 250 });
  });
  return Object.assign(state, { env, home, config });
}

test('portable brief compares complete snapshots only and never prints titles or credentials', { skip: !windows }, async t => {
  const f = await fixture(t);
  async function report() {
    const { stdout } = await promisify(execFile)(join(folder, 'zentao-mcp.exe'), ['--report'], { env: f.env, timeout: 12000 });
    assert.doesNotMatch(stdout, /fixture|test-secret|127\.0\.0\.1|local-only/);
    return JSON.parse(stdout);
  }
  const first = await report();
  assert.equal(first.complete, true);
  assert.equal(first.tasks.knownHoursLeft, 3.5);
  assert.equal(first.changes, null);
  f.partial = true;
  f.task.left = 1;
  assert.equal((await report()).complete, false);
  f.partial = false;
  f.task.left = 0;
  f.bug.status = 'closed';
  const after = await report();
  assert.deepEqual(after.changes.notSeen, ['bug-9']);
  assert.equal(after.changes.changed[0].before.left, 3.5);
  assert.equal(after.changes.changed[0].now.left, 0);
  assert.equal(f.writes, 0);
});

for (const mode of ['panel', 'ball']) {
  test(`packaged Tauri ${mode} with isolated WebView2 and Windows UI Automation`,
    { skip: !windows, timeout: 55000 }, async t => {
      const f = await fixture(t, mode);
      f.proc = spawn(join(folder, 'ZentaoWidget.exe'), [], { env: f.env, cwd: f.home, stdio: 'ignore' });
      await once(f.proc, 'spawn');
      const script = join(import.meta.dirname, 'fixtures/rust-desktop.ps1');
      const { stdout } = await promisify(execFile)('powershell.exe', [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', script,
        '-AppId', String(f.proc.pid), '-Mode', mode,
      ], { windowsHide: true, timeout: 45000 });
      assert.match(stdout, new RegExp(`Verified ${mode}`));
      assert.equal(f.proc.exitCode, null);
      if (mode === 'panel') {
        const saved = JSON.parse(await readFile(f.config, 'utf8'));
        assert.ok(saved.protectedPassword && !saved.password);
        assert.equal(saved.previewMode, 'off');
        assert.equal(f.writes, 1);
        assert.equal(f.task.status, 'doing');
      } else {
        assert.equal(f.downloads, 1);
        assert.equal(f.commentDownloads, 1);
        assert.equal(f.writes, 1);
      }
    });
}
