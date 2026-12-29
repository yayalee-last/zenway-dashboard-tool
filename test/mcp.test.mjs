import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import test from 'node:test';

const executable = process.platform === 'win32' ? 'zentao-mcp.exe' : 'zentao-mcp';
const binary = resolve(process.env.ZENTAO_MCP_BIN || join(import.meta.dirname, '../dist/rust/ZentaoWidget', executable));
const account = 'fixture-user';
const password = 'fixture-password-only';
const token = 'fixture-token-only';
const privateData = new RegExp(`${password}|${token}|private-server-body|other-user-content`);
const api = '/zentao/api.php/v1';

const task = {
  id: 7, name: '检查排期', assignedTo: { account }, status: 'doing', pri: '1',
  deadline: '2001-01-01', left: '3.5', desc: '<p>核对<b>日期</b></p>',
};
const bug = {
  id: 8, title: '列表显示异常', assignedTo: account, status: 'active',
  severity: '2', steps: '<p>打开列表</p>',
};

function failure(status) {
  const headers = status === 307 ? { location: '/redirect-target' } : {};
  return [status, { message: `private-server-body ${password} ${token}` }, headers];
}

// Each route returns JSON or [HTTP status, JSON, headers]. Reject unexpected I/O even
// when the tool is expected to fail, so a wrong request cannot pass a negative test.
async function start(t, routes = {}) {
  const dir = await mkdtemp(resolve(tmpdir(), 'zentao-mcp-'));
  const config = join(dir, 'fixture.json');
  const requests = [];
  let requestError;
  const server = createServer(async (req, res) => {
    try {
      const url = new URL(req.url, 'http://127.0.0.1');
      assert.ok(url.pathname.startsWith(`${api}/`), `Unexpected path ${url.pathname}`);
      assert.doesNotMatch(req.url, privateData);
      const path = url.pathname.slice(api.length);
      requests.push(path);
      if (path === '/tokens') {
        assert.equal(req.method, 'POST');
        let body = '';
        for await (const chunk of req) body += chunk;
        assert.deepEqual(JSON.parse(body), { account, password });
      } else {
        assert.equal(req.method, 'GET');
        assert.equal(req.headers.token, token);
      }
      const route = routes[path] ?? (path === '/tokens' ? [201, { token }] : undefined);
      assert.ok(route, `Unexpected request ${path}`);
      const reply = typeof route === 'function' ? route(url.searchParams) : route;
      const [status, data, headers] = Array.isArray(reply) ? reply : [200, reply];
      res.writeHead(status, { 'content-type': 'application/json', ...headers }).end(Buffer.isBuffer(data) ? data : JSON.stringify(data));
    } catch (error) {
      requestError ??= error;
      res.writeHead(500).end();
    }
  });

  let child, closed;
  let stderr = '';
  t.after(async () => {
    if (child) {
      child.stdin.end();
      const timer = setTimeout(() => child.kill('SIGKILL'), 1500);
      await closed;
      clearTimeout(timer);
    }
    await new Promise(resolve => server.close(resolve));
    await rm(dir, { recursive: true, force: true });
    assert.ifError(requestError);
    assert.doesNotMatch(stderr, privateData);
    if (child?.pid) assert.equal(child.exitCode, 0, 'MCP should exit cleanly on stdin EOF');
  });

  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const baseUrl = `http://127.0.0.1:${server.address().port}/zentao`;
  await writeFile(config, JSON.stringify({ baseUrl, account, password, urlMode: 'path', timeoutMs: 3000 }));
  child = spawn(binary, [], {
    cwd: dir, windowsHide: true, timeout: 15000, killSignal: 'SIGKILL',
    env: {
      SystemRoot: process.env.SystemRoot, NO_PROXY: '*', HOME: dir, USERPROFILE: dir,
      APPDATA: dir, LOCALAPPDATA: dir, ZENTAO_MCP_CONFIG: config,
    },
  });
  closed = new Promise(resolve => child.once('close', resolve));
  child.stderr.setEncoding('utf8').on('data', chunk => { stderr += chunk; });
  child.stdin.on('error', error => { requestError ??= error; });
  await once(child, 'spawn');
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  let serial = 0;
  function send(message) {
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`);
  }
  async function request(method, params = {}) {
    const id = ++serial;
    send({ id, method, params });
    for (;;) {
      const { done, value } = await lines.next();
      assert.ok(!done, `MCP exited before replying to ${method}`);
      assert.doesNotMatch(value, privateData);
      const message = JSON.parse(value);
      assert.equal(message.jsonrpc, '2.0');
      if (message.id === undefined && message.method?.startsWith('notifications/')) continue;
      assert.equal(message.id, id);
      return message;
    }
  }

  const init = await request('initialize', {
    protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'fixture', version: '1' },
  });
  assert.ok(init.result?.capabilities.tools);
  send({ method: 'notifications/initialized' });
  const invoke = (name, args = {}) => request('tools/call', { name, arguments: args });
  return {
    baseUrl, requests, invoke, dir,
    async tools() {
      return (await request('tools/list')).result.tools;
    },
    async call(name, args) {
      const { result, error } = await invoke(name, args);
      assert.ifError(error);
      assert.ok(!result.isError, JSON.stringify(result.content));
      assert.ok(result.content.some(c => c.type === 'text' && c.text.trim()));
      assert.ok(result.structuredContent);
      return result.structuredContent;
    },
    async rejects(name, args) {
      const { result, error } = await invoke(name, args);
      if (error) assert.ok([-32601, -32602].includes(error.code), JSON.stringify(error));
      else assert.equal(result.isError, true, `${name} should reject ${JSON.stringify(args)}`);
    },
  };
}

test('MCP reads screenshots and comment files without a desktop and rechecks current access', async t => {
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64');
  const row = {
    ...bug, steps: '<img src="/index.php?m=file&amp;f=read&amp;fileID=21"><img src="https://example.org/file-read-22.png">',
    actions: [{ comment: '补充<img src="file-read-23.png">', files: [{ id: 24, title: 'note.txt', size: 4 }] },
      { deleted: '1', comment: '<img src="file-read-25.png">' }],
  };
  const mcp = await start(t, {
    '/bugs/8': row,
    '/files/21': [200, png, { 'content-type': 'image/png' }],
    '/files/23': [200, Buffer.from('<html>login</html>')],
    '/files/24': [200, Buffer.from('note'), { 'content-disposition': 'attachment' }],
    '/tasks/7': { ...task, desc: '<img src="file-read-21.png">' },
  });
  const info = await mcp.call('get_bug', { id: 8 });
  assert.deepEqual(info.imageIds, [21, 23]);
  assert.match(info.description, /imageId=21/);
  assert.match(info.history[0].comment, /补充/);
  assert.equal(info.history[0].files[0].id, 24);
  assert.deepEqual(mcp.requests, ['/tokens', '/bugs/8']);
  for (const [name, id] of [['get_task', 7], ['get_bug', 8]]) {
    const { result } = await mcp.invoke(name, { id, imageId: 21 });
    assert.deepEqual(result.content, [{ type: 'image', mimeType: 'image/png', data: png.toString('base64') }]);
  }
  for (const imageId of [22, 23, 25]) await mcp.rejects('get_bug', { id: 8, imageId });
  await mcp.rejects('get_bug', { id: 8, attachmentId: 21 });
  const { path } = await mcp.call('get_bug', { id: 8, attachmentId: 24 });
  assert.ok(path.startsWith(join(mcp.dir, 'zentao-widget-mcp-files')));
  assert.equal(await readFile(path, 'utf8'), 'note');
  row.assignedTo = 'elsewhere';
  await mcp.rejects('get_bug', { id: 8, attachmentId: 24 });
  await mcp.rejects('get_bug', { id: 8, imageId: 21 });
  assert.deepEqual(mcp.requests.slice(-2), ['/bugs/8', '/bugs/8']);
});

test('MCP advertises only read-only tools and rejects invalid inputs before HTTP', async t => {
  const mcp = await start(t);
  const tools = await mcp.tools();
  assert.deepEqual(tools.map(tool => tool.name).sort(), ['get_bug', 'get_task', 'list_my_bugs', 'list_my_tasks']);
  for (const tool of tools) assert.equal(tool.annotations.readOnlyHint, true);
  for (const name of ['get_task', 'get_bug']) {
    for (const id of [0, -1, 1.5, Number.MAX_SAFE_INTEGER + 1, '7', '7/start', password, null, undefined]) {
      await mcp.rejects(name, { id });
    }
  }
  for (const name of ['list_my_tasks', 'list_my_bugs']) {
    for (const args of [{ limit: 0 }, { limit: 101 }, { offset: -1 }, { include_done: 'true' }]) {
      await mcp.rejects(name, args);
    }
  }
  await mcp.rejects('start_task', { id: 7 });
  await mcp.rejects('resolve_bug', { id: 8 });
  await mcp.rejects('get_task', { id: 7, action: 'close' });
  await mcp.rejects('get_task', { id: 7, imageId: 2, attachmentId: 3 });
  await mcp.rejects('get_bug', { id: 8, imageId: 0 });
  await mcp.rejects('get_task', { id: 7, attachmentId: '../test' });
  assert.deepEqual(mcp.requests, []);
});

test('task totals and overdue counts cover the filtered set across MCP pages', async t => {
  const pending = Array.from({ length: 50 }, (_, i) => ({
    ...task, id: 100 + i, assignedTo: account, pri: 2, deadline: '0000-00-00',
  }));
  const mcp = await start(t, {
    '/tasks': query => {
      assert.equal(query.get('assignedTo'), account);
      return { tasks: [...pending, task, { ...task, id: 9, status: 'done' }] };
    },
  });
  const first = await mcp.call('list_my_tasks');
  assert.equal(first.partial, false);
  assert.equal(first.total, 51);
  assert.equal(first.items.length, 50);
  assert.equal(first.nextOffset, 50);
  assert.equal(first.overdue, 1);
  assert.equal(first.items[0].title, task.name);
  assert.ok(first.items[0].daysUntilDue < 0);
  assert.equal(first.items[0].hours.left, 3.5);
  assert.equal(first.items[0].url, `${mcp.baseUrl}/task-view-7.html`);
  // A continuation should see the original page set. A new scheduled query should see the change.
  const removed = pending.pop();
  const last = await mcp.call('list_my_tasks', { offset: first.nextOffset });
  assert.deepEqual(last.items.map(i => i.id), [removed.id]);
  assert.equal(last.asOf, first.asOf);
  assert.equal(last.overdue, 1);
  assert.equal(last.nextOffset, null);
  const single = await mcp.call('list_my_tasks', { limit: 1 });
  assert.equal(single.total, 50);
  assert.equal(single.items.length, 1);
  assert.equal(single.nextOffset, 1);
  const page = await mcp.call('list_my_tasks', { offset: single.nextOffset, limit: 1 });
  assert.deepEqual(page.items.map(i => i.id), [first.items[1].id]);
  assert.equal(page.nextOffset, 2);
  const all = await mcp.call('list_my_tasks', { include_done: true, limit: 100 });
  assert.equal(all.items.length, 51);
  assert.equal(all.items.at(-1).id, 9);
  assert.equal(all.overdue, 1);
});

test('details return plain text only for the requested, non-deleted record assigned to me', async t => {
  const mcp = await start(t, {
    '/tasks/7': task,
    '/bugs/8': bug,
    '/tasks/9': { ...task, id: 9, assignedTo: 'elsewhere', desc: 'other-user-content' },
    '/bugs/10': { ...bug, id: 10, assignedTo: null, steps: 'other-user-content' },
    '/tasks/11': { ...task, id: 11, deleted: true },
    '/bugs/12': bug,
  });
  const detail = await mcp.call('get_task', { id: 7 });
  assert.equal(detail.item.id, 7);
  assert.equal(detail.description, '核对日期');
  const issue = await mcp.call('get_bug', { id: 8 });
  assert.equal(issue.item.severity, 2);
  assert.equal(issue.description, '打开列表');
  await mcp.rejects('get_task', { id: 9 });
  await mcp.rejects('get_bug', { id: 10 });
  await mcp.rejects('get_task', { id: 11 });
  await mcp.rejects('get_bug', { id: 12 });
});

test('product pages filter owners and deleted bugs, keeping resolved bugs until closed', async t => {
  const mcp = await start(t, {
    '/products': { products: [{ id: 1, name: '客户支持' }, { id: 2, deleted: 1 }] },
    '/products/1/bugs': query => query.get('page') === '1'
      ? { total: 5, bugs: [bug, { ...bug, id: 9, assignedTo: 'other', title: 'other-user-content' }] }
      : { total: 5, bugs: [
          { ...bug, id: 10, status: 'resolved', assignedTo: { account } },
          { ...bug, id: 11, status: 'closed' }, { ...bug, id: 12, deleted: 1 },
        ] },
  });
  const open = await mcp.call('list_my_bugs');
  assert.equal(open.partial, false);
  assert.deepEqual(open.items.map(i => i.id), [8, 10]);
  assert.equal(open.items[0].product, '客户支持');
  const all = await mcp.call('list_my_bugs', { include_done: true, limit: 2 });
  assert.equal(all.total, 3);
  assert.equal(all.nextOffset, 2);
  const last = await mcp.call('list_my_bugs', { include_done: true, limit: 2, offset: all.nextOffset });
  assert.deepEqual(last.items.map(i => i.id), [11]);
});

test('a short last page without total cannot erase an earlier reported gap', async t => {
  const mcp = await start(t, {
    '/products': { products: [{ id: 1 }] },
    '/products/1/bugs': query => query.get('page') === '1' ? { total: 2, bugs: [bug] } : { bugs: [] },
  });
  const report = await mcp.call('list_my_bugs');
  assert.deepEqual(report.items.map(i => i.id), [8]);
  assert.equal(report.partial, true);
});

test('unverified ownership is distinguished from an explicitly unassigned bug', async t => {
  let assignedTo = { realname: 'unknown' };
  const mcp = await start(t, {
    '/products': { products: [{ id: 1 }] },
    '/products/1/bugs': () => ({ bugs: [{ ...bug, assignedTo, title: 'other-user-content' }] }),
  });
  const unknown = await mcp.call('list_my_bugs');
  assert.equal(unknown.partial, true);
  assert.deepEqual(unknown.items, []);
  assignedTo = null;
  assert.equal((await mcp.call('list_my_bugs')).partial, false);
});

test('failure on a later product page preserves earlier bugs with an incomplete report', async t => {
  const mcp = await start(t, {
    '/products': { products: [{ id: 1 }] },
    '/products/1/bugs': query => query.get('page') === '1' ? { total: 2, bugs: [bug] } : failure(503),
  });
  const report = await mcp.call('list_my_bugs');
  assert.deepEqual(report.items.map(i => i.id), [8]);
  assert.equal(report.partial, true);
  assert.ok(report.warnings.length > 0);
});

const executions = { executions: [{ id: 1 }, { id: 2 }, { id: 3, status: 'closed' }, { id: 4, status: 'suspended' }] };
for (const status of [403, 404, 405]) {
  test(`HTTP ${status} on global tasks falls back and reports partial execution failures`, async t => {
    const mcp = await start(t, {
      '/tasks': failure(status),
      '/executions': executions,
      '/executions/1/tasks': query => {
        assert.equal(query.get('status'), 'assignedtome');
        return { tasks: [task] };
      },
      '/executions/2/tasks': failure(503),
    });
    const report = await mcp.call('list_my_tasks');
    assert.equal(report.source, 'executions');
    assert.deepEqual(report.items.map(i => i.id), [7]);
    assert.equal(report.partial, true);
    assert.ok(report.warnings.length > 0);
  });
}

test('concurrent execution queries stop after a single failed token refresh', async t => {
  let attempts = 0;
  const mcp = await start(t, {
    '/tokens': () => ++attempts === 1 ? [200, { data: { token } }] : failure(403),
    '/tasks': failure(403),
    '/executions': executions,
    '/executions/1/tasks': failure(401),
    '/executions/2/tasks': failure(401),
  });
  await mcp.rejects('list_my_tasks');
  assert.equal(attempts, 2);
});

for (const status of [307, 401]) {
  test(`HTTP ${status} during an execution scan fails the query despite another readable execution`, async t => {
    const mcp = await start(t, {
      '/tasks': failure(404),
      '/executions': executions,
      '/executions/1/tasks': { tasks: [task] },
      '/executions/2/tasks': failure(status),
    });
    await mcp.rejects('list_my_tasks');
    assert.ok(mcp.requests.includes('/executions/2/tasks'));
  });
}

test('an incomplete global list keeps confirmed records and merges execution results without duplicates', async t => {
  const mcp = await start(t, {
    '/tasks': { tasks: [task, { ...task, id: 9, assignedTo: 'other', name: 'other-user-content' },
      { ...task, id: 10, deleted: '1' }] },
    '/executions': executions,
    '/executions/1/tasks': { tasks: [{ ...task, id: 11 }] },
    '/executions/2/tasks': { tasks: [{ ...task, id: 11 }, { ...task, id: 12, assignedTo: null }] },
  });
  const report = await mcp.call('list_my_tasks');
  assert.deepEqual(report.items.map(i => i.id), [7, 11]);
  assert.equal(report.partial, true);
  assert.ok(report.warnings.length > 0);
});

test('failure of all task sources is not an empty report', async t => {
  const mcp = await start(t, {
    '/tasks': failure(404),
    '/executions': executions,
    '/executions/1/tasks': failure(503),
    '/executions/2/tasks': failure(503),
  });
  await mcp.rejects('list_my_tasks');
  const paths = mcp.requests.filter(p => p.endsWith('/tasks')).sort();
  assert.deepEqual(paths, ['/executions/1/tasks', '/executions/2/tasks', '/tasks']);
});

for (const [path, status] of [['/tokens', 403], ['/tokens', 307], ['/tasks', 307], ['/tasks', 401], ['/tasks', 500]]) {
  test(`${path} HTTP ${status} is not followed, exposed or treated as a missing global endpoint`, async t => {
    const mcp = await start(t, { [path]: failure(status) });
    await mcp.rejects('list_my_tasks');
    const attempts = mcp.requests.filter(p => p === path).length;
    assert.equal(attempts, status === 401 ? 2 : 1);
  });
}
