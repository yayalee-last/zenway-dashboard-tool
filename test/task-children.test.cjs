'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const { rendererFixture } = require('./fixtures/task-children.cjs');

const task = (id, status, account, extra = {}) => ({
  id, name: id === 10 ? 'Parent' : `Child ${id}`, status, account, realname: account,
  assignedTo: account, assignedRealname: account, left: 0, isMine: account === 'Me',
  readOnly: account !== 'Me', canAssign: true, childrenState: 'supplied', children: [], ...extra,
});
const parent = extra => task(10, 'doing', 'Me', { parent: -1, ...extra });
const plain = value => JSON.parse(JSON.stringify(value));

function taskFixture(details) {
  const tasks = new Map(details.map(item => [item.id, item]));
  const reads = [];
  const ui = rendererFixture(async id => {
    reads.push(id);
    const value = tasks.get(id);
    return value instanceof Error ? { ok: false, error: value.message } : { ok: true, task: value };
  });
  return { tasks, reads, ui };
}
const deferred = () => { let resolve; const promise = new Promise(done => { resolve = done; }); return { promise, resolve }; };

test('personal tasks must start before finish is available in the list and detail', () => {
  const { ui } = taskFixture([]);
  for (const [status, action, label] of [['wait', 'start', '开始任务'], ['doing', 'finish', '完成任务'], ['done', 'close', '关闭任务']]) {
    const item = task(7, status, 'Me', { kind: 'task' });
    const row = ui.row(item);
    for (const name of ['start', 'finish', 'close']) {
      assert.equal(row.querySelectorAll(`.${name}`).length, Number(name === action), `${status}: ${name}`);
    }
    ui.renderDetail(item);
    assert.deepEqual(ui.node('dt-foot').children.map(button => button.textContent), [label, '浏览器打开']);
  }
});

test('waiting team task can finish my share directly without closing the team task', async () => {
  const item = task(7, 'wait', 'Me', { kind: 'task', teamStatus: 'wait', teamMemberId: 21, left: 11, canAssign: false });
  const { ui } = taskFixture([item]);
  const row = ui.row(item);
  assert.equal(row.querySelectorAll('.start').length, 1);
  await row.querySelectorAll('.finish')[0].click();
  assert.equal(ui.pending().action, 'finish');
  assert.equal(ui.node('tm-consumed').value, '11');
  assert.equal(ui.node('tm-left').disabled, true);
  ui.renderDetail(item);
  assert.match(ui.node('dt-foot').textContent, /完成我的分工/);
  ui.renderDetail({ ...item, canFinish: false });
  assert.doesNotMatch(ui.node('dt-foot').textContent, /完成我的分工/);
  ui.renderDetail({ ...item, status: 'done', teamStatus: 'doing' });
  assert.equal(ui.node('dt-foot').children.length, 1);
});

test('reference children do not change homepage membership or task counts', async () => {
  const item = parent({ kind: 'task', pri: 2 });
  const { ui } = taskFixture([parent({ children: [task(11, 'doing', 'other'), task(12, 'done', 'other')] })]);
  ui.S.items = [item];
  ui.S.st = { items: ui.S.items, taskCount: 1 };
  ui.renderStatus();
  const row = ui.row(item);
  await ui.toggleTree(row, item, row.querySelectorAll('.expander')[0]);
  ui.renderStatus();
  assert.equal(ui.node('count').textContent, '1');
  assert.deepEqual(plain(ui.S.items.map(item => item.id)), [10]);
  assert.equal(ui.visibleItems().length, 1);
});

test('actual renderer detail shows owner/status/hours of all kids and only confirmed self gets write buttons', async () => {
  const other = task(11, 'done', 'other', { realname: 'Other person' });
  const detail = parent({ children: [other, task(12, 'wait', 'Me')] });
  const { ui } = taskFixture([detail, other]);
  ui.renderDetail(detail);
  const body = ui.node('dt-body');
  assert.equal(body.querySelectorAll('.task-child').length, 2);
  assert.match(body.textContent, /参考 · Other person · 已完成 · 剩0h/);
  assert.match(body.textContent, /我 · Me · 未开始/);
  assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 1);
  await body.querySelectorAll('.task-child')[0].click();
  // The actual click callback starts openDetail without returning its promise.
  await Promise.resolve(); await Promise.resolve();
  assert.equal(ui.DT.id, 11);
  assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 0);
  assert.match(body.textContent, /参考 · 仅可指派/);
  assert.equal(body.querySelectorAll('.dt-assign').length, 1);
  assert.equal(ui.node('dt-foot').children.length, 1, 'browser remains available');
  ui.openTaskAction('close', { id: 11, name: 'Other', readOnly: true, isMine: false });
  assert.equal(ui.pending(), null);
  for (const status of ['wait', 'doing', 'done']) {
    ui.renderDetail({ ...detail, status, isMine: true, readOnly: false });
    assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 1);
    ui.renderDetail({ ...detail, status, isMine: false, readOnly: true });
    assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 0);
  }
});

test('expanded tree opens child details inside widget and repeats collapse/reopen safely', async () => {
  const reference = task(12, 'done', 'other', { parent: 10, desc: '<p>Reference child detail</p>' });
  const { ui, reads } = taskFixture([parent({ children: [task(11, 'doing', 'Me'), reference] }), reference]);
  const item = { id: 11, name: 'Mine', status: 'doing', parent: 10 };
  ui.S.items = [item];
  const row = ui.row(item), button = row.querySelectorAll('.expander')[0];
  await ui.toggleTree(row, item, button);
  assert.equal(row.nextElementSibling.className, 'subs');
  assert.match(row.nextElementSibling.textContent, /参考 · other · 已完成/);
  assert.doesNotMatch(row.nextElementSibling.textContent, /Child 11/);
  await row.nextElementSibling.children[0].click();
  assert.match(ui.opened[0], /id=10/);
  await ui.toggleTree(row, item, button);
  assert.equal(row.nextElementSibling, undefined);
  await ui.toggleTree(row, item, button);
  assert.equal(row.nextElementSibling.className, 'subs');
  assert.deepEqual(reads, [10, 10]);

  await row.nextElementSibling.children[1].click();
  await new Promise(setImmediate);
  assert.equal(ui.DT.open, true);
  assert.equal(ui.DT.kind, 'task');
  assert.equal(ui.DT.id, 12);
  assert.equal(ui.node('list').hidden, true);
  assert.match(ui.node('dt-body').textContent, /Child 12/);
  assert.match(ui.node('dt-body').textContent, /Reference child detail/);
  assert.match(ui.node('dt-body').textContent, /参考 · 仅可指派/);
  assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 0);
  assert.equal(ui.opened.length, 1, 'child click must not open the browser');
  assert.deepEqual(reads, [10, 10, 12]);

  ui.closeDetail();
  assert.equal(ui.DT.open, false);
  assert.equal(ui.node('detail').hidden, true);
  assert.equal(ui.node('list').hidden, false);
  assert.deepEqual(plain(ui.S.items.map(task => task.id)), [11]);
  const returnedRow = ui.node('list').children[0];
  await ui.toggleTree(returnedRow, item, returnedRow.querySelectorAll('.expander')[0]);
  assert.match(returnedRow.nextElementSibling.textContent, /参考 · other · 已完成/);
});

test('tree distinguishes unknown/error/empty and resets disabled state for retry', async () => {
  let response = { ok: false, error: 'fixture denied' };
  const ui = rendererFixture(async () => response);
  const item = { id: 10, name: 'Unmarked parent', status: 'doing', parent: 0 };
  const row = ui.row(item), button = row.querySelectorAll('.expander')[0];
  await ui.toggleTree(row, item, button);
  assert.equal(button.disabled, false);
  assert.equal(row.nextElementSibling, undefined);
  response = { ok: true, task: { ...item, childrenState: 'unavailable', children: [] } };
  await ui.toggleTree(row, item, button);
  assert.match(row.nextElementSibling.textContent, /无法确认是否为空/);
  await ui.toggleTree(row, item, button);
  response = { ok: true, task: { ...item, childrenState: 'supplied', children: [] } };
  await ui.toggleTree(row, item, button);
  assert.match(row.nextElementSibling.textContent, /本次接口返回 0 条/);
});

test('inflight tree ignores duplicate requests and does not attach after list refresh', async () => {
  const pending = deferred(); let requests = 0;
  const ui = rendererFixture(() => { requests++; return pending.promise; });
  const item = { id: 10, name: 'Parent', parent: -1, status: 'doing' };
  const row = ui.row(item), button = row.querySelectorAll('.expander')[0];
  const first = ui.toggleTree(row, item, button);
  await ui.toggleTree(row, item, button);
  assert.equal(requests, 1);
  row.remove();
  pending.resolve({ ok: true, task: { ...item, childrenState: 'supplied', children: [] } });
  await first;
  assert.equal(button.disabled, false);
  assert.equal(ui.node('list').children.length, 0);
});

test('detail navigation replaces old actions with parent permissions, supports close-return and failed-read retry', async () => {
  const { ui, tasks } = taskFixture([task(10, 'doing', 'other'), task(11, 'wait', 'Me', { parent: 10 })]);
  await ui.openDetail({ id: 11 });
  assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 1);
  const up = ui.node('dt-body').querySelectorAll('.dt-sub')[0];
  assert.match(up.textContent, /#10/);
  await up.click(); await Promise.resolve(); await Promise.resolve();
  assert.equal(ui.DT.id, 10);
  assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 0);
  ui.closeDetail();
  assert.equal(ui.DT.open, false);
  assert.equal(ui.node('detail').hidden, true);
  assert.equal(ui.node('list').hidden, false);
  tasks.set(11, new Error('fixture denied'));
  await ui.openDetail({ id: 11 });
  assert.match(ui.node('dt-body').textContent, /fixture denied/);
  assert.equal(ui.node('dt-foot').hidden, true);
  tasks.set(11, task(11, 'wait', 'Me'));
  await ui.openDetail({ id: 11 });
  assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 1);
});

test('same-id detail requests, newer navigation, and close do not resurrect stale response/actions', async () => {
  const requests = [];
  const ui = rendererFixture(() => { const pending = deferred(); requests.push(pending); return pending.promise; });
  const first = ui.openDetail({ id: 10 });
  const second = ui.openDetail({ id: 10 });
  requests[1].resolve({ ok: true, task: { id: 10, name: 'New reference', status: 'doing', isMine: false, readOnly: true, children: [], childrenState: 'supplied' } });
  await second;
  requests[0].resolve({ ok: true, task: { id: 10, name: 'Old editable', status: 'doing', isMine: true, readOnly: false, children: [], childrenState: 'supplied' } });
  await first;
  assert.match(ui.node('dt-body').textContent, /New reference/);
  assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 0);
  const last = ui.openDetail({ id: 11 });
  ui.closeDetail();
  requests[2].resolve({ ok: true, task: { id: 11, name: 'After close', children: [] } });
  await last;
  assert.equal(ui.DT.open, false);
  assert.equal(ui.DT.data, null);
  assert.equal(ui.node('detail').hidden, true);
});

test('tree and detail bridge rejections are retryable without leaving old write controls', async () => {
  let reject = true;
  const task = { id: 10, name: 'Recovered', status: 'doing', children: [], childrenState: 'supplied', isMine: true, readOnly: false };
  const ui = rendererFixture(async () => { if (reject) throw new Error('bridge offline'); return { ok: true, task }; });
  const row = ui.row({ ...task, parent: -1 }), button = row.querySelectorAll('.expander')[0];
  await ui.toggleTree(row, task, button);
  assert.equal(button.disabled, false);
  assert.equal(row.nextElementSibling, undefined);
  await ui.openDetail({ id: 10 });
  assert.match(ui.node('dt-body').textContent, /读取任务失败/);
  assert.equal(ui.node('dt-foot').hidden, true);
  reject = false;
  await ui.loadDetail(10);
  assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 1);
  reject = true;
  await ui.loadDetail(10);
  assert.equal(ui.node('dt-foot').hidden, true);
  assert.equal(ui.DT.data, null);
});

test('detail response for previous id cannot replace newly navigated task', async () => {
  const old = deferred();
  const ui = rendererFixture(id => id === 10 ? old.promise : Promise.resolve({ ok: true, task: { id: 11, name: 'Current reference', status: 'doing', children: [], childrenState: 'supplied', isMine: false, readOnly: true } }));
  const first = ui.openDetail({ id: 10 });
  await ui.openDetail({ id: 11 });
  old.resolve({ ok: true, task: { id: 10, name: 'Old self task', status: 'doing', children: [], childrenState: 'supplied', isMine: true, readOnly: false } });
  await first;
  assert.equal(ui.DT.id, 11);
  assert.match(ui.node('dt-body').textContent, /Current reference/);
  assert.equal(ui.node('dt-foot').querySelectorAll('.primary').length, 0);
});
