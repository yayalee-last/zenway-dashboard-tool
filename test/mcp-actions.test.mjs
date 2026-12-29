import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import test from 'node:test';

const executable = process.platform === 'win32' ? 'zentao-mcp.exe' : 'zentao-mcp';
const binary = resolve(process.env.ZENTAO_MCP_BIN || join(import.meta.dirname, '../dist/rust/ZentaoWidget', executable));
const account = 'fixture', password = 'mock-password-only', token = 'mock-token-only';
const privateData = /mock-password-only|mock-token-only|private-upstream-body|private-user-email/;
const task = { id: 7, name: '模拟任务', assignedTo: { account }, status: 'wait' };
const bug = { id: 7, title: '模拟缺陷', assignedTo: account, status: 'active' };
const confirmed = { id: 7, confirm: true };
const writes = ['assign_task', 'close_bug', 'close_task', 'finish_task', 'resolve_bug', 'start_task'];

// Use a real stdio session with a separate pending response for every request.
// Sending a second call while the first is blocked must not serialize the test itself.
async function start(t, routes = {}, { allow = '1', config = 'fixture.json' } = {}) {
  const dir = await mkdtemp(join(tmpdir(), 'zentao-mcp-actions-'));
  let failure, child, closed;
  let stderr = '';
  const requests = [];
  const server = createServer(async (req, res) => {
    try {
      assert.ok(req.url.startsWith('/zt/api.php/v1/'), req.url);
      const route = `${req.method} ${req.url.slice('/zt/api.php/v1'.length)}`;
      requests.push(route);
      let raw = '';
      req.setEncoding('utf8');
      for await (const chunk of req) raw += chunk;
      const body = raw ? JSON.parse(raw) : undefined;
      res.setHeader('content-type', 'application/json');
      if (route === 'POST /tokens') {
        assert.deepEqual(body, { account, password });
        return res.writeHead(201).end(JSON.stringify({ token }));
      }
      assert.equal(req.headers.token, token);
      assert.ok(Object.hasOwn(routes, route), `Unexpected request ${route}`);
      const handler = routes[route];
      const result = typeof handler === 'function' ? await handler(body, res) : handler;
      if (!res.writableEnded && !res.destroyed) res.end(JSON.stringify(result));
    } catch (error) {
      failure ??= error;
      if (!res.headersSent) res.writeHead(500);
      res.end();
    }
  });
  t.after(async () => {
    if (child) {
      child.stdin.end();
      const timer = setTimeout(() => child.kill('SIGKILL'), 2000);
      await closed;
      clearTimeout(timer);
    }
    server.closeAllConnections();
    await new Promise(resolve => server.close(resolve));
    await rm(dir, { recursive: true, force: true });
    assert.ifError(failure);
    assert.doesNotMatch(stderr, privateData);
    if (child?.pid) assert.equal(child.exitCode, 0);
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const baseUrl = `http://127.0.0.1:${server.address().port}/zt`;
  const settings = JSON.stringify({ account, password, baseUrl, timeoutMs: 3000 });
  await writeFile(join(dir, 'fixture.json'), settings);
  // A valid fallback makes accidental use of it observable when the explicit path is bad.
  await mkdir(join(dir, 'zentao-widget-rust'));
  await writeFile(join(dir, 'zentao-widget-rust/config.json'), settings);
  child = spawn(binary, [], {
    cwd: dir, windowsHide: true, timeout: 15000, killSignal: 'SIGKILL',
    env: {
      SystemRoot: process.env.SystemRoot, NO_PROXY: '*', HOME: dir, USERPROFILE: dir,
      APPDATA: dir, LOCALAPPDATA: dir, ZENTAO_MCP_ALLOW_WRITE: allow,
      ZENTAO_MCP_CONFIG: config === 'relative' ? 'fixture.json' : join(dir, config),
    },
  });
  const pending = new Map();
  closed = new Promise(resolve => child.once('close', resolve));
  child.stderr.setEncoding('utf8').on('data', chunk => { stderr += chunk; });
  child.stdin.on('error', error => { failure ??= error; });
  createInterface({ input: child.stdout }).on('line', line => {
    try {
      assert.doesNotMatch(line, privateData);
      const message = JSON.parse(line);
      if (message.id === undefined && message.method?.startsWith('notifications/')) return;
      assert.ok(pending.has(message.id));
      pending.get(message.id).resolve(message);
      pending.delete(message.id);
    } catch (error) {
      failure ??= error;
      for (const request of pending.values()) request.reject(error);
    }
  }).on('close', () => {
    for (const request of pending.values()) request.reject(new Error('MCP exited early'));
  });
  await once(child, 'spawn');
  let serial = 0;
  function send(data) {
    child.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...data }) + '\n');
  }
  function request(method, params) {
    const id = ++serial;
    const reply = Promise.withResolvers();
    pending.set(id, reply);
    send({ id, method, params });
    return reply.promise;
  }
  const init = await request('initialize', {
    protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'fixture', version: '1' },
  });
  assert.ok(init.result?.capabilities.tools);
  send({ method: 'notifications/initialized' });
  return {
    requests,
    async tools() { return (await request('tools/list', {})).result.tools; },
    async call(name, args = confirmed, outcome = 'verified') {
      const { result, error } = await request('tools/call', { name, arguments: args });
      if (outcome === 'invalid') {
        if (error) assert.ok([-32601, -32602].includes(error.code));
        else assert.equal(result.isError, true, name);
        return;
      }
      assert.ifError(error);
      assert.equal(Boolean(result.isError), !['verified', 'read'].includes(outcome));
      const data = result.structuredContent;
      assert.deepEqual(JSON.parse(result.content[0].text), data);
      if (outcome !== 'read') {
        assert.equal(data.outcome, outcome);
        assert.equal(data.ok, outcome === 'verified');
        assert.equal(data.retrySafe, outcome === 'rejected');
      }
      return data;
    },
  };
}

test('only the exact opt-in exposes the six non-idempotent write tools', async t => {
  const disabled = await start(t, {}, { allow: 'true' });
  assert.equal((await disabled.tools()).length, 4);
  for (const name of writes) await disabled.call(name, confirmed, 'invalid');
  assert.deepEqual(disabled.requests, []);
  const enabled = await start(t);
  const tools = await enabled.tools();
  const mutating = tools.filter(tool => !tool.annotations.readOnlyHint);
  assert.deepEqual(mutating.map(tool => tool.name).sort(), writes);
  assert.equal(tools.length, 10);
  for (const tool of mutating) {
    assert.equal(tool.annotations.destructiveHint, true);
    assert.equal(tool.annotations.idempotentHint, false);
    assert.equal(tool.inputSchema.additionalProperties, false);
    assert.ok(tool.inputSchema.required.includes('id') && tool.inputSchema.required.includes('confirm'));
    assert.equal(tool.inputSchema.properties.confirm.const, true);
    for (const confirm of [false, 'true', 1, undefined]) {
      await enabled.call(tool.name, { id: 7, confirm }, 'invalid');
    }
  }
  assert.deepEqual(enabled.requests, []);
});

test('invalid explicit paths cannot fall back to desktop configuration', async t => {
  for (const config of ['relative', 'missing.json']) {
    const mcp = await start(t, {}, { config });
    await mcp.call('close_task', confirmed, 'invalid');
    assert.deepEqual(mcp.requests, []);
  }
});

test('rejects unknown tools and unsafe fields before making HTTP requests', async t => {
  const mcp = await start(t);
  for (const id of [0, -1, 1.2, '7', '7/close', Number.MAX_SAFE_INTEGER + 1]) {
    await mcp.call('close_task', { id, confirm: true }, 'invalid');
  }
  for (const [name, args] of [
    ['delete_task', {}], ['start_task', { consumed: 1 }], ['start_task', { left: 0 }],
    ['start_task', { left: 1, assignedTo: 'other' }], ['start_task', { left: '1' }],
    ['finish_task', { currentConsumed: -1 }], ['finish_task', { left: 1000001 }],
    ['finish_task', { realStarted: '2026-01-02 09:00', finishedDate: '2026-01-01 10:00' }],
    ['finish_task', { realStarted: '2026-02-31 16:00' }], ['close_task', { closedReason: 'cancel' }],
    ['assign_task', {}], ['assign_task', { assignedTo: 'a b' }], ['assign_task', { assignedTo: 'a', status: 'done' }],
    ['resolve_bug', { resolution: 'duplicate' }], ['resolve_bug', { duplicateBug: -1 }],
    ['resolve_bug', { resolvedBuild: ' ' }], ['resolve_bug', { resolution: 'unknown' }],
    ['close_bug', { comment: 'x\0y' }], ['close_bug', { comment: 'x'.repeat(20001) }],
    ['close_task', { method: 'DELETE', path: '/tasks/7' }],
  ]) await mcp.call(name, { ...confirmed, ...args }, 'invalid');
  assert.deepEqual(mcp.requests, []);
});

test('all MCP writes check fresh ownership, status, deleted flag and record id', async t => {
  const routes = {};
  const mcp = await start(t, routes);
  for (const name of writes) {
    const isTask = name.endsWith('_task');
    const status = { close_task: 'done', finish_task: 'doing', close_bug: 'resolved', resolve_bug: 'active' }[name] || 'wait';
    const args = name === 'start_task' ? { left: 1 } : name === 'assign_task' ? { assignedTo: 'other' } : {};
    const path = isTask ? 'GET /tasks/7' : 'GET /bugs/7';
    for (const invalid of [{ assignedTo: 'elsewhere' }, { assignedTo: null }, { status: 'unknown' },
      { deleted: '1' }, { deleted: null }, { deleted: '?' }, { id: 8 }]) {
      routes[path] = { ...(isTask ? task : bug), status, ...invalid };
      await mcp.call(name, { ...confirmed, ...args }, 'rejected');
    }
  }
  routes['GET /tasks/7'] = { ...task, status: 'done' };
  await mcp.call('finish_task', confirmed, 'rejected');
  routes['GET /tasks/7'] = task;
  await mcp.call('finish_task', confirmed, 'rejected');
  await mcp.call('close_task', confirmed, 'rejected');
  assert.ok(mcp.requests.slice(1).every(path => path.startsWith('GET /tasks/') || path.startsWith('GET /bugs/')));
});

test('parallel task uses my hours and verifies my completion while teammates are still working', async t => {
  const me = { id: 21, task: '7', account, status: 'wait', left: '11.00', estimate: 11, consumed: 0 };
  const other = { ...me, id: 22, account: 'another' };
  const row = { ...task, assignedTo: null, mode: 'multi', team: [other, me], left: 22, operateMenu: ['start', 'finish'] };
  const mcp = await start(t, {
    [`GET /tasks?recPerPage=100&assignedTo=${account}`]: () => ({ total: 1, tasks: [{ ...row, assignedTo: account }] }),
    'GET /tasks/7': () => row,
    'POST /tasks/7/finish': body => {
      assert.equal(body.currentConsumed, 11);
      assert.equal(body.assignedTo, undefined);
      row.status = 'doing';
      Object.assign(me, { status: 'done', left: 0, consumed: 11 });
      return {};
    },
  });
  const list = () => mcp.call('list_my_tasks', {}, 'read');
  assert.equal((await list()).items[0].hours.left, 11);
  assert.equal((await mcp.call('get_task', { id: 7 }, 'read')).item.hours.left, 11);
  const finish = { ...confirmed, currentConsumed: 11 };
  assert.equal((await mcp.call('finish_task', finish)).status, 'done');
  assert.equal((await list()).total, 0);
  const { item } = await mcp.call('get_task', { id: 7 }, 'read');
  assert.equal(item.teamStatus, 'doing');
  assert.equal(item.status, 'done');
  await mcp.call('finish_task', finish, 'rejected');
  await mcp.call('close_task', confirmed, 'rejected');
  assert.equal(mcp.requests.filter(p => p === 'POST /tasks/7/finish').length, 1);
});

test('team permission and identity are checked before and after writing', async t => {
  const me = { id: 21, task: 7, account, status: 'wait' };
  const row = { ...task, mode: 'multi', operateMenu: ['finish'] };
  const mcp = await start(t, {
    'GET /tasks/7': () => row,
    'POST /tasks/7/finish': () => {
      row.status = 'done';
      row.team = [{ ...me, id: 22, status: 'done' }];
      return {};
    },
  });
  for (const team of [[], [me, me], [{ ...me, task: 8 }], [{ ...me, account: 'other' }]]) {
    row.team = team;
    await mcp.call('finish_task', confirmed, 'rejected');
  }
  row.team = [me];
  row.operateMenu = ['start'];
  await mcp.call('finish_task', confirmed, 'rejected');
  row.operateMenu = ['finish'];
  await mcp.call('finish_task', { ...confirmed, currentConsumed: 1 }, 'unknown');
  assert.equal(mcp.requests.filter(p => p === 'POST /tasks/7/finish').length, 1);
});

test('task transitions preserve owner, use REST v1 hours and verify even after a lost response', async t => {
  const row = { ...task, assignedTo: { account: 'Fixture' } };
  const realStarted = '2026-01-02 09:00:00', finishedDate = '2026-01-02 10:00:00';
  const mcp = await start(t, {
    'GET /tasks/7': () => row,
    'POST /tasks/7/start': (body, res) => {
      assert.deepEqual(body, { assignedTo: 'Fixture', consumed: 0, left: 3, realStarted });
      row.status = 'doing';
      res.destroy();
    },
    'POST /tasks/7/finish': body => {
      assert.deepEqual(body, { realStarted, finishedDate, consumed: 1.5, currentConsumed: 1.5, left: 0, comment: '完成' });
      row.status = 'done';
      return { status: 'success' };
    },
    'POST /tasks/7/close': body => {
      assert.deepEqual(body, { closedReason: 'done', comment: '' });
      row.status = 'closed';
      return { message: 'private-upstream-body' };
    },
  });
  assert.equal((await mcp.call('start_task', { ...confirmed, left: 3, realStarted })).status, 'doing');
  assert.equal((await mcp.call('finish_task', { ...confirmed, currentConsumed: 1.5, realStarted, finishedDate, comment: '完成' })).status, 'done');
  assert.equal((await mcp.call('close_task')).status, 'closed');
  assert.deepEqual(mcp.requests, ['POST /tokens', ...['start', 'finish', 'close'].flatMap(action => [
    'GET /tasks/7', `POST /tasks/7/${action}`, 'GET /tasks/7',
  ])]);
});

test('zero remaining hours may finish on start and bug resolution uses safe defaults', async t => {
  const currentTask = { ...task }, currentBug = { ...bug };
  const mcp = await start(t, {
    'GET /tasks/7': () => currentTask,
    'POST /tasks/7/start': () => { currentTask.status = 'done'; },
    'GET /bugs/7': () => currentBug,
    'POST /bugs/7/resolve': body => {
      assert.deepEqual(body, { resolution: 'fixed', resolvedBuild: 'trunk' });
      currentBug.status = 'resolved';
    },
    'POST /bugs/7/close': body => {
      assert.deepEqual(body, { comment: '验证通过' });
      currentBug.status = 'closed';
    },
  });
  assert.equal((await mcp.call('start_task', { ...confirmed, consumed: 1, left: 0 })).status, 'done');
  assert.equal((await mcp.call('resolve_bug')).status, 'resolved');
  assert.equal((await mcp.call('close_bug', { ...confirmed, comment: '验证通过' })).status, 'closed');
});

test('assignment checks paged internal users, uses a narrow PUT and confirms status and owner', async t => {
  const row = { ...task, status: 'done' };
  const routes = {
    'GET /tasks/7': () => row,
    'GET /users?limit=200&page=1': { total: 2, users: [{ account }] },
    'GET /users?limit=200&page=2': { total: 2, users: [] },
    'PUT /tasks/7': body => {
      assert.deepEqual(body, { assignedTo: 'next' });
      row.assignedTo = 'next';
    },
  };
  const mcp = await start(t, routes);
  const args = { ...confirmed, assignedTo: 'next' };
  await mcp.call('assign_task', { ...confirmed, assignedTo: account }, 'rejected');
  await mcp.call('assign_task', args, 'rejected');
  routes['GET /users?limit=200&page=2'].users.push({ account: 'next', email: 'private-user-email' });
  await mcp.call('assign_task', { ...confirmed, assignedTo: 'absent' }, 'rejected');
  assert.equal((await mcp.call('assign_task', args)).status, 'done');
  await mcp.call('get_task', { id: 7 }, 'invalid');
  await mcp.call('assign_task', { ...confirmed, assignedTo: account }, 'rejected');
  assert.equal(mcp.requests.filter(route => route === 'PUT /tasks/7').length, 1);
});

test('assignment refuses an ownership change during personnel lookup', async t => {
  const row = { ...task };
  const mcp = await start(t, {
    'GET /tasks/7': () => row,
    'GET /users?limit=200&page=1': () => {
      row.assignedTo = 'someone-else';
      return { total: 1, users: [{ account: 'next' }] };
    },
    'PUT /tasks/7': () => { row.assignedTo = 'next'; },
  });
  await mcp.call('assign_task', { ...confirmed, assignedTo: 'next' }, 'rejected');
  assert.ok(!mcp.requests.includes('PUT /tasks/7'));
});

test('assignment needs both the new account and unchanged status on readback', async t => {
  for (const result of [{ assignedTo: account }, { assignedTo: 'next', status: 'doing' }]) {
    const row = { ...task };
    const mcp = await start(t, {
      'GET /tasks/7': () => row,
      'GET /users?limit=200&page=1': { total: 1, users: [{ account: 'next' }] },
      'PUT /tasks/7': () => Object.assign(row, result),
    });
    await mcp.call('assign_task', { ...confirmed, assignedTo: 'next' }, 'unknown');
    await mcp.call('start_task', { ...confirmed, left: 1 }, 'unknown');
    assert.equal(mcp.requests.filter(route => route === 'PUT /tasks/7').length, 1);
  }
});

test('a redirect or failed verification locks the record until a new valid detail read', async t => {
  const row = { ...task, status: 'done' };
  let count = 0;
  const mcp = await start(t, {
    'GET /tasks/7': () => row,
    'POST /tasks/7/close': (_, res) => {
      count++;
      if (count === 1) res.writeHead(307, { location: '/never-follow' }).end('private-upstream-body');
      else row.status = 'closed';
    },
  });
  await mcp.call('close_task', confirmed, 'unknown');
  await mcp.call('close_task', confirmed, 'unknown');
  assert.equal(mcp.requests.length, 4);
  row.deleted = '?';
  await mcp.call('get_task', { id: 7 }, 'read');
  row.deleted = '0';
  await mcp.call('close_task', confirmed, 'unknown');
  assert.equal(count, 1);
  await mcp.call('get_task', { id: 7 }, 'read');
  await mcp.call('close_task');
  assert.equal(count, 2);
});

test('an in-flight action and a stale detail response cannot trigger or unlock a second write', async t => {
  const started = Promise.withResolvers(), release = Promise.withResolvers();
  const preflight = Promise.withResolvers(), proceed = Promise.withResolvers();
  let reads = 0;
  const mcp = await start(t, {
    'GET /bugs/7': async () => {
      if (++reads === 1) {
        started.resolve();
        await release.promise;
      } else if (reads === 2) {
        preflight.resolve();
        await proceed.promise;
      }
      return bug;
    },
    'POST /bugs/7/resolve': (_, res) => res.writeHead(401).end('private-upstream-body'),
  });
  const staleRead = mcp.call('get_bug', { id: 7 }, 'read');
  await Promise.race([started.promise, staleRead]);
  const write = mcp.call('resolve_bug', confirmed, 'unknown');
  await Promise.race([preflight.promise, write]);
  await mcp.call('close_bug', confirmed, 'pending');
  proceed.resolve();
  assert.equal((await write).status, 'active');
  release.resolve();
  await staleRead;
  await mcp.call('resolve_bug', confirmed, 'unknown');
  assert.deepEqual(mcp.requests, ['POST /tokens', 'GET /bugs/7', 'GET /bugs/7', 'POST /bugs/7/resolve', 'GET /bugs/7']);
});
