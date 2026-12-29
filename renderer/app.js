'use strict';

const $ = (id) => document.getElementById(id);

const STATUS_LABEL = {
  wait: '未开始',
  doing: '进行中',
  pause: '已暂停',
  done: '已完成',
  closed: '已关闭',
  cancel: '已取消',
};

/** 缺陷状态跟任务不是一套词 */
const BUG_STATUS = { active: '激活', resolved: '已解决', closed: '已关闭' };
const SEV_LABEL = { 1: '致命', 2: '严重', 3: '一般', 4: '建议' };
const BUG_TYPE = {
  codeerror: '代码错误',
  config: '配置相关',
  install: '安装部署',
  security: '安全相关',
  performance: '性能问题',
  standard: '标准规范',
  automation: '测试脚本',
  designdefect: '设计缺陷',
  others: '其他',
};
const RESOLUTION_LABEL = {
  fixed: '已解决',
  bydesign: '设计如此',
  duplicate: '重复 Bug',
  external: '外部原因',
  notrepro: '无法重现',
  postponed: '延期处理',
  willnotfix: '不予解决',
  tostory: '转需求',
};

const { daysUntil, urgentOf, isDone, compareItems } = window.ItemOrder;

const S = {
  items: [],
  cfg: {},
  st: { ok: false, items: [], at: 0, error: null, needSetup: true },
  filter: 'open',
  spinning: false,
  up: {},
  upDismissed: false,
};

/* ---------------- 工具 ---------------- */


function fmtClock(ts) {
  if (!ts) return '--:--';
  const d = new Date(ts);
  const p = (n) => String(n).padStart(2, '0');
  return `${p(d.getHours())}:${p(d.getMinutes())}`;
}

function dueLabel(item) {
  if (!item.deadline) return '';
  const n = daysUntil(item.deadline);
  const md = item.deadline.slice(5);
  if (n === null) return md;
  if (n < 0) return `逾期 ${-n} 天`;
  if (n === 0) return '今天到期';
  if (n === 1) return '明天到期';
  if (n <= 7) return `${n} 天后`;
  return md;
}

function el(tag, cls, text) {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined && text !== null) n.textContent = text;
  return n;
}

function glyph(name, cls = '') {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('class', `glyph ${cls}`.trim());
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  use.setAttribute('href', `#i-${name}`);
  svg.append(use);
  return svg;
}

/* ---------------- 渲染 ---------------- */

function visibleItems() {
  let arr = S.items.slice();
  const f = S.filter;

  if (f === 'open') arr = arr.filter((i) => !isDone(i));
  else if (f === 'bug') arr = arr.filter((i) => i.kind === 'bug' && !isDone(i));
  else if (f === 'overdue') arr = arr.filter((i) => !isDone(i) && daysUntil(i.deadline) !== null && daysUntil(i.deadline) < 0);

  arr.sort((a, b) => compareItems(a, b, S.cfg.sortMode));
  return arr;
}

function renderList() {
  $('list-sort').hidden = S.filter !== 'all';
  const list = $('list');
  const items = visibleItems();
  list.replaceChildren();

  if (items.length) {
    const frag = document.createDocumentFragment();
    for (const it of items) frag.append(renderItem(it));
    list.append(frag);
    return;
  }

  if (S.st.needSetup || !S.cfg.baseUrl) {
    list.append(renderEmpty('还没连上禅道', '填一下地址和账号，任务和缺陷就挂桌面上了', '去配置'));
  } else if (S.st.error) {
    list.append(renderEmpty('拉取失败', S.st.error, '检查连接'));
  } else if (S.st.warnings?.length) {
    list.append(renderEmpty('部分数据未能确认', S.st.warnings.join(' / '), '检查连接'));
  } else if (S.filter === 'bug') {
    list.append(
      S.st.bugWarn
        ? renderEmpty('缺陷没拉下来', S.st.bugWarn, '检查连接')
        : renderEmpty('没有派给你的缺陷', '测试提给你的 bug 会出现在这儿', null)
    );
  } else if (S.filter === 'all' || S.filter === 'open') {
    list.append(
      S.items.length
        ? renderEmpty('这一栏是空的', '切到别的分栏看看', null)
        : renderEmpty('没有待办', '安心干活', null)
    );
  } else {
    list.append(renderEmpty('这一栏是空的', '切到「未完成」看看', null));
  }
}

function renderEmpty(title, sub, btnText) {
  const box = el('div', 'empty');
  const mark = el('div', 'empty-mark');
  mark.append(glyph(btnText ? 'inbox' : 'check'));
  box.append(mark);
  box.append(el('div', 'big', title));
  box.append(el('div', null, sub));
  if (btnText) {
    const b = el('button', 'btn primary', btnText);
    b.style.flex = 'none';
    b.style.padding = '0 18px';
    b.addEventListener('click', openSettings);
    box.append(b);
  }
  return box;
}

function taskActions(it) {
  const status = String(it.status).toLowerCase();
  const actions = [];
  if (status === 'wait' && it.canStart !== false) actions.push(['start', '开始']);
  if ((status === 'doing' || (it.teamStatus && status === 'wait')) && it.canFinish !== false) actions.push(['finish', '完成']);
  if (status === 'done' && !it.teamStatus) actions.push(['close', '关闭']);
  return actions;
}

function renderItem(it) {
  if (it.kind === 'bug') return renderBugItem(it);

  const urgent = urgentOf(it);
  const statusLower = String(it.status || '').toLowerCase();

  const row = el('div', 'item');
  row.dataset.urgent = urgent;
  row.dataset.status = statusLower;
  row.title = `${it.fullName || it.name}\n#${it.id}${it.execution ? ` · ${it.execution}` : ''}`;

  row.append(el('div', 'bar'));

  const body = el('div', 'body');
  const head = el('div', 'head');

  // 已知父子关系直接展开该组；列表未提供 children 时仍允许按需查看，
  // 不为了发现缺失的父任务标记而给每条列表自动请求详情。
  if (it.parent > 0 || Number(it.parent) === -1 || it.isParent > 0 || it.childrenState !== 'supplied') {
    const exp = el('button', 'expander');
    exp.title = '查看子任务（本次接口可见范围）';
    exp.addEventListener('click', (e) => {
      e.stopPropagation();
      toggleTree(row, it, exp);
    });
    head.append(exp);
  }

  head.append(glyph('inbox', 'item-kind'), el('div', 'name', it.name));
  body.append(head);

  const meta = el('div', 'meta');

  const pri = el('span', 'pri-dot');
  pri.dataset.pri = String(it.pri || 0);
  pri.append(el('i'));
  pri.append(el('span', null, it.pri ? `P${it.pri}` : '-'));
  meta.append(pri);

  meta.append(el('span', `tag ${statusLower}`, STATUS_LABEL[statusLower] || it.status || ''));
  if (it.teamStatus) meta.append(el('span', 'tag', '团队 · 我'));

  if (it.left > 0) meta.append(el('span', null, `剩 ${it.left}h`));

  if (it.deadline) {
    meta.append(el('span', `due ${urgent}`, dueLabel(it)));
  } else if (it.execution) {
    meta.append(el('span', 'due', String(it.execution).replace(/^【[^】]+】/, '')));
  }

  body.append(meta);
  row.append(body);

  const acts = el('div', 'acts');
  for (const [action, label] of taskActions(it)) acts.append(mkAct(label, action, it));
  if (acts.children.length) row.append(acts);

  row.addEventListener('click', () => {
    openDetail(it);
  });

  return row;
}

/** 缺陷条目：比任务多一个严重程度，少工时就、子任务那套 */
function renderBugItem(it) {
  const st = String(it.status || '').toLowerCase();
  const urgent = urgentOf(it);

  const row = el('div', 'item bug');
  row.dataset.urgent = urgent;
  row.dataset.status = st;
  row.dataset.kind = 'bug';
  row.title = `${it.name}\n缺陷 #${it.id}${it.product ? ` · ${it.product}` : ''}`;

  row.append(el('div', 'bar'));

  const body = el('div', 'body');
  const head = el('div', 'head');
  head.append(glyph('bug', 'item-kind'), el('div', 'name', it.name));
  body.append(head);

  const meta = el('div', 'meta');
  meta.append(el('span', 'tag bug', 'BUG'));
  meta.append(el('span', `tag b-${st}`, it.statusName || BUG_STATUS[st] || it.status || ''));
  meta.append(mkSev(it.severity));
  if (it.pri) meta.append(el('span', 'pri-txt', `P${it.pri}`));

  if (it.deadline) meta.append(el('span', `due ${urgent}`, dueLabel(it)));
  else if (it.product) meta.append(el('span', 'due muted', String(it.product).replace(/^【[^】]+】/, '')));

  body.append(meta);
  row.append(body);

  const acts = el('div', 'acts');
  if (st === 'active') acts.append(mkBugAct('解决', 'resolve', it));
  else if (st === 'resolved') acts.append(mkBugAct('关闭', 'close', it));
  if (acts.children.length) row.append(acts);

  row.addEventListener('click', () => openDetail(it));
  return row;
}

function mkSev(n) {
  const s = el('span', 'sev');
  s.dataset.sev = String(Number(n) || 0);
  s.textContent = n ? `S${n}` : 'S-';
  s.title = n ? `严重程度：${SEV_LABEL[n] || n}` : '未设置严重程度';
  return s;
}

function mkBugAct(text, action, it) {
  const b = el('button', `act ${action}`, text);
  b.prepend(glyph('check'));
  b.addEventListener('click', (e) => {
    e.stopPropagation();
    openBugAction(action, it);
  });
  return b;
}

function mkAct(text, action, it) {
  const b = el('button', `act ${action}`, text);
  b.prepend(glyph(action === 'start' ? 'play' : action === 'close' ? 'close' : 'check'));
  b.addEventListener('click', (e) => {
    e.stopPropagation();
    openTaskAction(action, it);
  });
  return b;
}

function taskUrl(id) {
  const base = String(S.cfg.baseUrl || '').replace(/\/+$/, '');
  return S.cfg.urlMode === 'get'
    ? `${base}/index.php?m=task&f=view&id=${id}`
    : `${base}/task-view-${id}.html`;
}

/* ---------------- 展开子任务 ---------------- */

function childSummary(child) {
  const status = String(child.status || '').toLowerCase();
  const owner = child.realname || child.account || '负责人未知';
  return `${child.isMine === true ? '我' : '参考'} · ${owner} · ${STATUS_LABEL[status] || child.status || '状态未知'} · 剩${child.left || 0}h`;
}

function childrenNotice(task) {
  if (task.childrenState === 'partial') return '部分子任务数据无法识别；仅展示本次可读取的条目，请在禅道网页核对';
  if (task.childrenState !== 'supplied') return '接口未返回子任务数据，无法确认是否为空；请在禅道网页核对';
  if (!task.children.length) return '本次接口返回 0 条子任务（权限范围内）';
  return '';
}

async function toggleTree(row, it, btn) {
  if (btn.disabled) return;
  const next = row.nextElementSibling;
  if (next && next.classList.contains('subs')) {
    next.remove();
    btn.classList.remove('open');
    requestAnimationFrame(autoHeight);
    return;
  }

  btn.disabled = true;
  const pid = it.parent > 0 && !(it.isParent > 0) ? it.parent : it.id;
  let r;
  try {
    r = await window.zt.taskDetail(pid);
  } catch {
    r = { ok: false, error: '拉取子任务失败，请重试' };
  } finally {
    btn.disabled = false;
  }
  if (!row.isConnected) return;

  if (!r.ok) return toast(r.error || '拉取子任务失败', 'bad');

  // 服务端本次返回的可见子任务都展示；当前行本身不重复，且不并入个人待办。
  const kids = (r.task.children || []).filter((c) => c.id !== it.id);

  const box = el('div', 'subs');

  // 叶子任务：先给一条父任务，方便一眼看出自己这条属于哪个大需求
  if (pid !== it.id && r.task.name) {
    const up = el('div', 'sub up');
    up.textContent = `↳ ${r.task.name}`;
    up.title = `父任务：${r.task.name}`;
    up.addEventListener('click', (e) => {
      e.stopPropagation();
      window.zt.open(taskUrl(pid));
    });
    box.append(up);
  }

  for (const c of kids) {
    const st = String(c.status || '').toLowerCase();
    const line = el('div', 'sub');
    line.title = `${c.name}\n${childSummary(c)}`;
    line.append(el('span', `sdot ${st}`, ''));
    line.append(el('span', 'sname', c.name));
    line.append(el('span', 'swho', childSummary(c)));
    line.addEventListener('click', (e) => {
      e.stopPropagation();
      openDetail({ id: c.id });
    });
    box.append(line);
  }

  const notice = childrenNotice(r.task);
  if (notice) {
    const more = el('div', 'sub more');
    more.textContent = notice;
    more.addEventListener('click', (e) => {
      e.stopPropagation();
      window.zt.open(taskUrl(pid));
    });
    box.append(more);
  }

  row.insertAdjacentElement('afterend', box);
  btn.classList.add('open');
  requestAnimationFrame(autoHeight);
}

/* ---------------- 快速流转 ---------------- */

let pending = null;
let taskDialogSeq = 0;
const taskWrites = new Map();
const uncertainTaskWrites = new Map();

function actionKey(kind, id) { return `${S.cfg.baseUrl || ''}|${S.cfg.account || ''}|${kind}:${id}`; }
function setActionError(id, text, uncertain = false, kind = 'task') {
  const box = $(id);
  box.hidden = false;
  box.textContent = text;
  box.title = '点击在禅道网页查看记录';
  box.style.cursor = 'pointer';
  box.onclick = () => {
    const itemId = kind === 'task' ? (pending && pending.it.id) : (bugPending && bugPending.it.id);
    if (itemId) window.zt.open(kind === 'task' ? taskUrl(itemId) : bugUrl(itemId));
  };
}

function showActionFailure(kind, session, result) {
  const task = kind === 'task', prefix = task ? 'tm' : 'bm';
  const unknown = result?.outcome !== 'rejected';
  $(prefix + '-ok').disabled = unknown || (task && session.action === 'assign' && (!session.usersLoaded || !session.assignedTo));
  $(prefix + '-ok').textContent = task && session.action === 'assign' ? '确认指派' : '确认';
  setActionError(prefix + '-err', unknown
    ? `操作结果未知：${result?.error || '请求未能确认'}。请先在禅道网页检查记录，再重新打开${task ? '任务' : '缺陷'}详情后操作；不会自动重试。`
    : (result?.error || '操作失败，请重试。'), unknown, kind);
}

function settleReopenedAction(kind, item, key, result) {
  if (actionKey(kind, item.id) !== key) return;
  const task = kind === 'task', prefix = task ? 'tm' : 'bm';
  const session = task ? pending : bugPending;
  // 只同步同一记录的结果，保留重开弹窗里的输入，不关闭新弹窗。
  if (session && session.it.id === item.id && !$(task ? 'task-modal' : 'bug-modal').hidden) {
    if (result?.ok !== true) return showActionFailure(kind, session, result);
    session.completed = true;
    $(prefix + '-err').hidden = true;
    $(prefix + '-ok').disabled = true;
    $(prefix + '-ok').textContent = '操作已完成';
    toast('上次操作已完成，请关闭此窗口查看最新详情。', 'ok');
  }
  if (result?.ok === true && DT.open && DT.kind === kind && DT.id === item.id) {
    return task ? loadDetail(item.id) : loadBugDetail(item.id);
  }
}

function bugUrl(id) {
  const base = String(S.cfg.baseUrl || '').replace(/\/+$/, '');
  return `${base}/index.php?m=bug&f=view&id=${id}`;
}

function openTaskAction(action, it) {
  if (action !== 'assign' && (it.readOnly === true || it.isMine === false)) return toast('参考任务只读，请在禅道网页处理', 'bad');
  if (action === 'assign' && it.canAssign !== true) return toast('任务状态不可确认，请重新打开详情', 'bad');
  const key = actionKey('task', it.id);
  pending = { action, it, token: ++taskDialogSeq, users: [], usersLoaded: false, assignedTo: '' };
  const locked = taskWrites.has(key);
  const uncertain = uncertainTaskWrites.has(key);
  const finishing = action === 'finish';
  const closing = action === 'close';
  const assigning = action === 'assign';
  $('tm-title').textContent = assigning ? '快速指派' : closing ? '关闭任务' : finishing ? '完成任务' : '开始任务';
  if (it.teamStatus) $('tm-title').textContent = finishing ? '完成我的分工' : '开始我的分工';
  $('tm-left').disabled = Boolean(it.teamStatus && finishing);
  $('tm-hours').hidden = closing || assigning;
  $('tm-assign').hidden = !assigning;
  $('tm-close-note').hidden = !closing;
  $('tm-task').textContent = it.name;
  $('tm-consumed-label').textContent = finishing ? '本次消耗（小时）' : '预计消耗（小时）';
  $('tm-consumed').value = finishing ? String(it.left || 0) : '0.5';
  $('tm-left').value = finishing ? '0' : String(it.teamStatus ? it.left : it.left || 72);
  $('tm-err').hidden = true;
  $('tm-ok').disabled = locked || uncertain || assigning;
  $('tm-ok').textContent = locked ? '请求处理中…' : assigning ? '确认指派' : '确认';
  if (locked) setActionError('tm-err', '该任务操作仍在处理中，请稍后重新打开操作。', false);
  else if (uncertain) setActionError('tm-err', '操作结果未能确认。请先在禅道网页检查记录，再重新打开任务详情后操作；不会自动重试。', true);
  $('task-modal').hidden = false;
  window.zt.setTaskDialogOpen(true);
  if (assigning) {
    $('tm-assigned-current').textContent = `当前：${it.assignedRealname || it.assignedTo || '未指派'}`;
    $('tm-user-search').value = '';
    $('tm-assignee').replaceChildren();
    $('tm-assignee').disabled = true;
    $('tm-assign-note').textContent = '正在读取人员…';
    $('tm-user-search').focus();
    return loadTaskAssignees(pending);
  }
  if (closing) {
    // outerHeight 与原生窗口同为 DIP；页面缩放后的 innerHeight 会偏小。
    // 保留较高的列表/详情尺寸，避免原点击位置落到窗口外触发悬浮收起。
    window.zt.resize(Math.max(window.outerHeight, 320));
    $('tm-ok').focus();
    return;
  }
  $('tm-consumed').focus();
  $('tm-consumed').select();
}

async function loadTaskAssignees(session) {
  let result;
  try {
    await window.zt.resize(Math.max(window.outerHeight, 600));
    if (pending !== session) return;
    result = await window.zt.taskAssignees(session.it.id);
  }
  catch (error) { result = { ok: false, error: error.message || '读取人员失败' }; }
  if (pending !== session) return;
  if (!result.ok) {
    $('tm-assign-note').textContent = '请关闭后重新打开指派窗口重试';
    setActionError('tm-err', result.error || '读取人员失败');
    return;
  }
  session.users = result.users;
  session.usersLoaded = true;
  renderTaskAssignees();
}

function renderTaskAssignees() {
  if (!pending || pending.action !== 'assign') return;
  const session = pending;
  const query = $('tm-user-search').value.trim().toLowerCase();
  const users = session.users.filter(user => `${user.realname} ${user.account}`.toLowerCase().includes(query));
  const select = $('tm-assignee');
  select.replaceChildren();
  for (const user of users) {
    const option = el('option', null, `${user.realname || user.account}（${user.account}）${user.account === session.it.assignedTo ? ' · 当前' : ''}`);
    option.value = user.account;
    option.disabled = user.account === session.it.assignedTo;
    select.append(option);
  }
  select.disabled = !session.usersLoaded;
  select.value = '';
  session.assignedTo = '';
  $('tm-ok').disabled = true;
  $('tm-assign-note').textContent = !session.usersLoaded ? '正在读取人员…' : users.length ? '选择人员后点击「确认指派」' : '没有匹配的人员';
}

function selectTaskAssignee() {
  if (!pending || pending.action !== 'assign') return;
  pending.assignedTo = $('tm-assignee').value;
  const key = actionKey('task', pending.it.id);
  $('tm-ok').disabled = pending.completed || !pending.assignedTo || taskWrites.has(key) || uncertainTaskWrites.has(key);
}

function closeTaskAction() {
  $('task-modal').hidden = true;
  window.zt.setTaskDialogOpen(false);
  pending = null;
  requestAnimationFrame(autoHeight);
}

async function confirmTaskAction() {
  if (!pending) return;
  const session = pending;
  const { action, it } = session;
  const key = actionKey('task', it.id);
  if (session.completed || taskWrites.has(key) || uncertainTaskWrites.has(key)) return;
  if (action === 'assign' && (!session.usersLoaded || !session.users.some(user => user.account === session.assignedTo && user.account !== it.assignedTo))) {
    return setActionError('tm-err', '请先选择指派人员');
  }
  const consumed = Number($('tm-consumed').value) || 0;
  const left = Number($('tm-left').value) || 0;
  const btn = $('tm-ok');
  btn.disabled = true;
  btn.textContent = '提交中…';

  taskWrites.set(key, session.token);
  const payload = action === 'assign' ? { assignedTo: session.assignedTo } : action === 'close' ? { closedReason: 'done' }
    : action === 'finish' ? { currentConsumed: consumed, left } : { consumed, left };
  let r;
  const request = { id: it.id, action, payload };
  if (it.teamStatus) request.teamMemberId = it.teamMemberId;
  try { r = await window.zt.taskAction(request); }
  catch (e) { r = { ok: false, outcome: 'unknown', error: e?.message || '请求结果未知' }; }
  taskWrites.delete(key);
  const current = pending === session && session.token === taskDialogSeq && !$('task-modal').hidden;
  if (r?.ok !== true) {
    const unknown = r?.outcome !== 'rejected';
    if (unknown) uncertainTaskWrites.set(key, session.token);
    if (current) showActionFailure('task', session, r);
    else settleReopenedAction('task', it, key, r);
    return;
  }

  if (!current) return settleReopenedAction('task', it, key, r);
  closeTaskAction();
  toast(action === 'assign' ? '指派成功' : action === 'close' ? '任务已关闭' : action === 'finish' || r.status === 'done' ? '已完成' : '已开始', 'ok');
  if (DT.open && DT.kind === 'task' && DT.id === it.id) {
    if (action === 'finish') closeDetail();
    else loadDetail(DT.id);
  }
}

/* ---------------- 缺陷流转（解决 / 关闭） ---------------- */

let bugPending = null;
let bugDialogSeq = 0;
const bugWrites = new Map();
const uncertainBugWrites = new Map();

function openBugAction(action, it) {
  const key = actionKey('bug', it.id);
  bugPending = { action, it, token: ++bugDialogSeq };
  const locked = bugWrites.has(key);
  const uncertain = uncertainBugWrites.has(key);
  const resolving = action === 'resolve';
  $('bm-title').textContent = resolving ? '解决缺陷' : '关闭缺陷';
  $('bm-task').textContent = it.name || it.title || `缺陷 #${it.id}`;
  $('bm-resolve-fields').hidden = !resolving;
  $('bm-resolution').value = 'fixed';
  $('bm-build').value = 'trunk';
  $('bm-comment-label').textContent = resolving ? '备注（可选）' : '关闭原因（可选）';
  $('bm-comment').placeholder = resolving ? '改了什么 / 为什么这么解决' : '为什么可以关闭，比如已验证通过';
  $('bm-comment').value = '';
  $('bm-err').hidden = true;
  $('bm-ok').disabled = locked || uncertain;
  $('bm-ok').textContent = locked ? '请求处理中…' : '确认';
  if (locked) setActionError('bm-err', '该缺陷操作仍在处理中，请稍后重新打开操作。', false, 'bug');
  else if (uncertain) setActionError('bm-err', '操作结果未能确认。请先在禅道网页检查记录，再重新打开缺陷详情后操作；不会自动重试。', true, 'bug');
  $('bug-modal').hidden = false;
  window.zt.resize(560);
  $('bm-comment').focus();
}

function closeBugAction() {
  $('bug-modal').hidden = true;
  bugPending = null;
  requestAnimationFrame(autoHeight);
}

async function confirmBugAction() {
  if (!bugPending) return;
  const session = bugPending;
  const { action, it } = session;
  const key = actionKey('bug', it.id);
  if (session.completed || bugWrites.has(key) || uncertainBugWrites.has(key)) return;
  const comment = $('bm-comment').value.trim();
  const payload =
    action === 'resolve'
      ? { resolution: $('bm-resolution').value, resolvedBuild: $('bm-build').value.trim() || 'trunk', comment }
      : { comment };

  const btn = $('bm-ok');
  btn.disabled = true;
  btn.textContent = '提交中…';
  bugWrites.set(key, session.token);
  let r;
  try { r = await window.zt.bugAction({ id: it.id, action, payload }); }
  catch (e) { r = { ok: false, outcome: 'unknown', error: e?.message || '请求结果未知' }; }
  bugWrites.delete(key);
  const current = bugPending === session && session.token === bugDialogSeq && !$('bug-modal').hidden;
  if (r?.ok !== true) {
    const unknown = r?.outcome !== 'rejected';
    if (unknown) uncertainBugWrites.set(key, session.token);
    if (current) showActionFailure('bug', session, r);
    else settleReopenedAction('bug', it, key, r);
    return;
  }

  if (!current) return settleReopenedAction('bug', it, key, r);
  closeBugAction();
  toast(action === 'resolve' ? '已标记为解决' : '缺陷已关闭', 'ok');
  if (DT.open && DT.kind === 'bug' && DT.id === it.id) loadBugDetail(it.id);
}

/* ---------------- 任务详情（挂件内直接看） ---------------- */

const DT = { open: false, kind: 'task', id: 0, data: null, request: 0 };

function fmtDT(v) {
  if (!v) return '';
  const s = String(v);
  let d = new Date(/^\d{4}-\d{2}-\d{2}[ T]\d{2}/.test(s) && !s.endsWith('Z') ? s.replace(' ', 'T') : s);
  if (Number.isNaN(d.getTime())) return s.slice(0, 16).replace('T', ' ');
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

function detailUrl() {
  return DT.data.url || (DT.kind === 'bug' ? bugUrl(DT.data.id) : taskUrl(DT.data.id));
}

async function openDetail(it) {
  DT.open = true;
  DT.kind = it.kind === 'bug' ? 'bug' : 'task';
  DT.id = it.id;
  DT.data = null;
  $('dt-id').textContent = `${DT.kind === 'bug' ? '缺陷 ' : ''}#${it.id}`;
  $('dt-body').replaceChildren(el('div', 'dt-empty', '读取中…'));
  $('dt-foot').hidden = true;
  $('list').hidden = true;
  $('tabs').hidden = true;
  $('detail').hidden = false;
  $('dt-body').scrollTop = 0;
  window.zt.resize(600);
  if (DT.kind === 'bug') await loadBugDetail(it.id);
  else await loadDetail(it.id);
}

async function loadBugDetail(id) {
  if (!DT.open || DT.kind !== 'bug' || DT.id !== id) return;
  const request = ++DT.request;
  const key = actionKey('bug', id), uncertainty = uncertainBugWrites.get(key);
  $('dt-foot').hidden = true;
  let r;
  try { r = await window.zt.bugDetail(id); }
  catch { r = { ok: false, error: '读取缺陷失败，请重试' }; }
  if (!DT.open || DT.kind !== 'bug' || DT.id !== id || DT.request !== request) return;
  if (!r.ok) {
    $('dt-body').replaceChildren(el('div', 'dt-empty', r.error || '读取失败'));
    return;
  }
  DT.data = r.bug;
  if (r.bug.writeStateKnown !== false && uncertainty !== undefined && uncertainBugWrites.get(key) === uncertainty && !bugWrites.has(key)) uncertainBugWrites.delete(key);
  renderBugDetail(r.bug);
}

async function loadDetail(id) {
  if (!DT.open || DT.kind !== 'task' || DT.id !== id) return;
  const request = ++DT.request;
  const key = actionKey('task', id), uncertainty = uncertainTaskWrites.get(key);
  $('dt-foot').hidden = true;
  let r;
  try {
    r = await window.zt.taskDetail(id);
  } catch {
    r = { ok: false, error: '读取任务失败，请重试' };
  }
  if (!DT.open || DT.kind !== 'task' || DT.id !== id || DT.request !== request) return;
  if (!r.ok) {
    DT.data = null;
    $('dt-body').replaceChildren(el('div', 'dt-empty', r.error || '读取失败'));
    return;
  }
  DT.data = r.task;
  if (r.task.writeStateKnown !== false && uncertainty !== undefined && uncertainTaskWrites.get(key) === uncertainty && !taskWrites.has(key)) uncertainTaskWrites.delete(key);
  renderDetail(r.task);
}

function closeDetail() {
  DT.open = false;
  DT.request++;
  DT.kind = 'task';
  DT.data = null;
  $('detail').hidden = true;
  $('list').hidden = false;
  $('tabs').hidden = false;
  renderAll();
}

/** 图片大多已经内联成 data URL；万一还是加载失败，就换成可点的占位条 */
function fixImages(root) {
  const imgs = [...root.querySelectorAll('img')];
  for (const [i, img] of imgs.entries()) {
    const src = img.getAttribute('data-orig') || img.getAttribute('src') || '';
    img.style.cursor = 'zoom-in';
    img.title = '点击查看大图';
    img.tabIndex = 0;
    img.setAttribute('role', 'button');
    img.setAttribute('aria-label', '查看大图');
    const preview = async (e) => {
      e.preventDefault();
      e.stopPropagation();
      try {
        const result = await window.zt.previewImage(img.currentSrc || img.src);
        if (!result.ok) toast(result.error, 'bad');
      } catch {
        toast('图片预览打开失败，请重试', 'bad');
      }
    };
    img.addEventListener('click', preview);
    img.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') preview(e);
    });

    const mark = () => {
      if (!img.isConnected) return;
      const ph = el('div', 'imgph');
      ph.title = src;
      ph.append(el('span', 'imgph-ico', '图'));
      ph.append(el('span', null, `图片 ${i + 1}`));
      ph.append(el('span', 'imgph-open', '浏览器打开'));
      ph.addEventListener('click', (e) => {
        e.stopPropagation();
        if (src) window.zt.open(src);
      });
      img.replaceWith(ph);
    };
    img.addEventListener('error', mark, { once: true });
    if (img.complete && img.naturalWidth === 0) mark();
  }
}

function renderAttachments(body, files, kind, id) {
  if (!files || !files.length) return;
  body.append(el('div', 'dt-h', `附件 ${files.length}`));
  for (const f of files) {
    const line = el('button', 'dt-sub dt-file');
    line.type = 'button';
    line.title = f.name;
    line.append(glyph('file'), el('span', 'sname', f.name));
    const label = el('span', 'swho', '打开');
    line.append(label);
    const error = el('div', 'dt-file-error');
    error.hidden = true;
    error.setAttribute('role', 'alert');
    line.addEventListener('click', async () => {
      line.disabled = true;
      label.textContent = '打开中…';
      error.hidden = true;
      try {
        const result = await window.zt.openAttachment({ kind, id, fileId: f.id });
        if (!result.ok) {
          error.textContent = result.error;
          error.hidden = false;
        }
      } catch {
        error.textContent = '附件打开失败，请重试';
        error.hidden = false;
      } finally {
        line.disabled = false;
        label.textContent = '打开';
      }
    });
    body.append(line, error);
  }
}

function renderHistory(body, history, kind, id) {
  if (!history?.length) return;
  body.append(el('div', 'dt-h', '动态'));
  const log = el('div', 'dt-log');
  for (const h of history) {
    const lg = el('div', 'lg');
    lg.append(el('b', null, h.actor || '系统'));
    lg.append(document.createTextNode(` ${fmtDT(h.date)}`));
    if (h.text) lg.append(el('div', null, h.text));
    if (h.comment) {
      const c = el('span', 'cmt');
      c.innerHTML = h.comment;
      lg.append(c);
    }
    renderAttachments(lg, h.files, kind, id);
    log.append(lg);
  }
  body.append(log);
}

function renderDetail(t) {
  const body = $('dt-body');
  const st = String(t.status || '').toLowerCase();
  body.replaceChildren();

  body.append(el('div', 'dt-title', t.name));

  const badges = el('div', 'dt-badges');
  badges.append(el('span', `tag ${st}`, STATUS_LABEL[st] || t.status || ''));
  if (t.readOnly !== false || t.isMine !== true) badges.append(el('span', 'tag reference', t.canAssign === true ? '参考 · 仅可指派' : '参考 · 只读'));

  const pri = el('span', 'pri-dot');
  pri.dataset.pri = String(t.pri || 0);
  pri.append(el('i'));
  pri.append(el('span', null, t.pri ? `P${t.pri}` : '-'));
  badges.append(pri);

  if (t.deadline) badges.append(el('span', `due ${urgentOf(t)}`, dueLabel(t)));
  body.append(badges);

  const grid = el('div', 'dt-grid');
  const kv = (k, v, strong, onClick) => {
    if (v === undefined || v === null) return;
    const s = String(v).trim();
    if (!s || s === '-' || s === '/') return;
    const c = el('div', 'kv');
    c.append(el('div', 'k', k));
    const value = el(onClick ? 'button' : 'div', strong ? 'v strong' : onClick ? 'v dt-assign' : 'v', onClick ? `${s} ›` : s);
    if (onClick) {
      value.type = 'button';
      value.title = '快速指派';
      value.setAttribute('aria-label', `快速指派，当前${s}`);
      value.addEventListener('click', onClick);
    }
    c.append(value);
    grid.append(c);
  };
  kv('所属迭代', t.executionName);
  kv('模块', t.moduleTitle);
  kv('指派给', t.teamStatus ? '团队' : t.assignedRealname || '负责人未知', false, t.canAssign === true ? () => openTaskAction('assign', t) : null);
  if (t.teamStatus) kv('团队状态', STATUS_LABEL[t.teamStatus] || t.teamStatus);
  kv(t.teamStatus && t.isMine ? '我的预计/已耗/剩' : '工时 预计/已耗/剩', `${t.estimate || 0} / ${t.consumed || 0} / ${t.left || 0} h`, true);
  kv('截止', t.deadline || '未设置');
  kv('创建', `${t.openedBy || ''}${t.openedDate ? ` · ${fmtDT(t.openedDate)}` : ''}`);
  if (t.realStarted) kv('开始', fmtDT(t.realStarted));
  if (t.finishedDate) kv('完成', fmtDT(t.finishedDate));
  if (t.storyTitle) kv('关联需求', t.storyTitle);
  if (grid.children.length) body.append(grid);

  // 父任务
  if (t.parent > 0) {
    body.append(el('div', 'dt-h', '父任务'));
    const up = el('div', 'dt-sub');
    up.append(el('span', 'sname', t.parentName || `#${t.parent}`));
    up.append(el('span', 'swho', '点开'));
    up.addEventListener('click', () => openDetail({ id: t.parent }));
    body.append(up);
  }

  // 描述
  body.append(el('div', 'dt-h', '任务描述'));
  if (t.desc && t.desc.trim()) {
    const d = el('div', 'dt-desc');
    d.innerHTML = t.desc;
    body.append(d);
    fixImages(d);
  } else {
    body.append(el('div', 'dt-empty', '这条任务没写描述'));
  }

  renderAttachments(body, t.files, 'task', t.id);

  // 子任务
  if (t.children && t.children.length) {
    body.append(el('div', 'dt-h', `子任务（本次可见 ${t.children.length}）`));
    for (const c of t.children) {
      const cst = String(c.status || '').toLowerCase();
      const line = el('div', 'dt-sub task-child');
      line.append(el('span', `sdot ${cst}`, ''));
      line.append(el('span', 'sname', c.name));
      line.append(el('span', 'swho', childSummary(c)));
      line.addEventListener('click', () => openDetail({ id: c.id }));
      body.append(line);
    }
  }
  const notice = childrenNotice(t);
  if (notice) body.append(el('div', 'dt-empty', notice));

  renderHistory(body, t.history, 'task', t.id);

  // 底部动作
  const foot = $('dt-foot');
  foot.replaceChildren();
  if (t.isMine === true && t.readOnly === false) {
    taskActions(t).forEach(([action, label], index) => {
      const b = el('button', index ? 'btn ghost' : 'btn primary', label + (t.teamStatus ? '我的分工' : '任务'));
      b.addEventListener('click', () => openTaskAction(action, t));
      foot.append(b);
    });
  }
  const open = el('button', 'btn ghost', '浏览器打开');
  open.addEventListener('click', () => window.zt.open(t.url || taskUrl(t.id)));
  foot.append(open);
  foot.hidden = false;
}

/** 缺陷详情：重现步骤是富文本，图片同样内联成 data URL */
function renderBugDetail(b) {
  const body = $('dt-body');
  const st = String(b.status || '').toLowerCase();
  body.replaceChildren();

  body.append(el('div', 'dt-title', b.title));

  const badges = el('div', 'dt-badges');
  badges.append(el('span', `tag b-${st}`, b.statusName || BUG_STATUS[st] || b.status || ''));
  badges.append(mkSev(b.severity));
  const pri = el('span', 'pri-dot');
  pri.dataset.pri = String(b.pri || 0);
  pri.append(el('i'));
  pri.append(el('span', null, b.pri ? `P${b.pri}` : '-'));
  badges.append(pri);
  if (b.deadline) badges.append(el('span', `due ${urgentOf(b)}`, dueLabel(b)));
  if (Number(b.activatedCount) > 0) badges.append(el('span', 'b-act', `激活 ${b.activatedCount} 次`));
  body.append(badges);

  const grid = el('div', 'dt-grid');
  const kv = (k, v, strong) => {
    if (v === undefined || v === null) return;
    const s = String(v).trim();
    if (!s || s === '-' || s === '/') return;
    const c = el('div', 'kv');
    c.append(el('div', 'k', k));
    c.append(el('div', strong ? 'v strong' : 'v', s));
    grid.append(c);
  };
  kv('所属产品', b.productName);
  kv('所属项目', b.projectName);
  kv('模块', b.moduleTitle);
  kv('类型', BUG_TYPE[b.type] || b.type);
  kv('创建', `${b.openedBy || ''}${b.openedDate ? ` · ${fmtDT(b.openedDate)}` : ''}`);
  kv('指派给', b.assignedTo);
  kv('截止', b.deadline ? String(b.deadline).slice(0, 10) : '未设置');
  if (b.resolution) kv('解决方案', RESOLUTION_LABEL[b.resolution] || b.resolution, true);
  if (b.resolvedBuild) kv('解决版本', b.resolvedBuild);
  if (b.resolvedBy) kv('解决人', b.resolvedBy);
  if (b.resolvedDate) kv('解决时间', fmtDT(b.resolvedDate));
  if (b.closedDate) kv('关闭时间', fmtDT(b.closedDate));
  if (b.storyTitle) kv('关联需求', b.storyTitle);
  if (b.taskName) kv('关联任务', b.taskName);
  if (grid.children.length) body.append(grid);

  body.append(el('div', 'dt-h', '重现步骤'));
  if (b.steps && b.steps.trim()) {
    const d = el('div', 'dt-desc');
    d.innerHTML = b.steps;
    body.append(d);
    fixImages(d);
  } else {
    body.append(el('div', 'dt-empty', '这条缺陷没写重现步骤'));
  }

  renderAttachments(body, b.files, 'bug', b.id);

  renderHistory(body, b.history, 'bug', b.id);

  const foot = $('dt-foot');
  foot.replaceChildren();
  const act = st === 'active' ? ['resolve', '解决缺陷'] : st === 'resolved' ? ['close', '关闭缺陷'] : null;
  if (act && b.writeStateKnown !== false) {
    const btn = el('button', 'btn primary', act[1]);
    btn.addEventListener('click', () => openBugAction(act[0], b));
    foot.append(btn);
  }
  const open = el('button', 'btn ghost', '浏览器打开');
  open.addEventListener('click', () => window.zt.open(b.url));
  foot.append(open);
  foot.hidden = false;
}

/* ---------------- toast ---------------- */

let toastTimer = null;

function toast(msg, kind) {
  const t = $('toast');
  t.className = `toast${kind ? ` ${kind}` : ''}`;
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    t.hidden = true;
  }, 2400);
}

function renderStatus() {
  const st = $('status');
  st.classList.remove('err');
  st.classList.toggle('connected', Boolean(S.st.ok && !S.st.error));
  st.replaceChildren();
  st.title = '';

  const openTasks = S.items.filter((i) => i.kind !== 'bug' && !isDone(i)).length;
  const openBugs = S.items.filter((i) => i.kind === 'bug' && !isDone(i)).length;

  if (S.st.error) {
    st.classList.add('err');
    st.textContent = S.st.error;
    st.title = S.st.error;
  } else if (S.st.ok) {
    st.textContent = `${fmtClock(S.st.at)} · 任务 ${openTasks} · 缺陷 ${openBugs}`;
    if (S.st.warnings?.length) {
      st.classList.add('err');
      st.textContent += ' · 数据不全';
      st.title = S.st.warnings.join(' / ');
    } else if (S.st.bugWarn) st.title = `缺陷没拉下来：${S.st.bugWarn}`;
    else if (S.st.bugTruncated) st.title = '缺陷太多，只统计了最近一部分，剩下的去禅道看';
  } else {
    st.textContent = '等待刷新…';
  }

  $('count').textContent = String(openTasks + openBugs);
}

/* ---------------- 更新 ---------------- */

function renderUpdate() {
  const up = S.up || {};
  const bar = $('update-bar');
  const show = Boolean(up.downloading) || (up.hasUpdate && !S.upDismissed);
  bar.hidden = !show;

  const text = $('ub-text');
  const go = $('ub-go');
  const cancel = $('ub-cancel');
  cancel.hidden = !up.canCancel;
  cancel.disabled = !up.canCancel;
  $('ub-close').hidden = Boolean(up.downloading);
  text.title = up.error || up.notes || '';

  if (up.downloading) {
    text.textContent = up.canCancel
      ? (up.percent != null ? `正在下载更新 ${up.percent}%` : '正在下载更新…')
      : '正在准备更新…';
    go.hidden = true;
    go.disabled = true;
  } else if (show) {
    text.textContent = up.error ? '更新失败，可重试' : `新版本 ${up.latest}（当前 v${up.current || '—'}）`;
    go.hidden = false;
    go.disabled = false;
    go.textContent = up.error ? '重试' : '更新';
  }

  // 设置面板里那行版本号
  const ver = $('ver-text');
  if (ver) ver.textContent = `当前版本 v${up.current || '—'}`;
  $('btn-settings-link').textContent = up.current ? `设置 · v${up.current}` : '设置';
}

function openUpdate() {
  S.upDismissed = false;
  renderUpdate();
  requestAnimationFrame(autoHeight);
}

function updateNote(msg, kind) {
  const box = $('ver-note');
  if (!box) return;
  box.hidden = !msg;
  box.className = `ver-note${kind === 'fail' ? ' fail' : ''}`;
  box.textContent = msg || '';
}

async function checkUpdateManual() {
  const btn = $('btn-check-update');
  btn.disabled = true;
  btn.textContent = '检查中…';
  updateNote('');
  try {
    const r = await window.zt.checkUpdate();
    S.up = r;
    renderUpdate();
    if (r.error) updateNote(r.error, 'fail');
    else if (r.hasUpdate) updateNote(`发现新版本 ${r.latest}，点底部「更新」即可`);
    else updateNote(`已是最新版本（v${r.current}）`);
  } catch (e) {
    updateNote(String(e.message || e), 'fail');
  } finally {
    btn.disabled = false;
    btn.textContent = '检查更新';
  }
}

async function doInstallUpdate() {
  const go = $('ub-go');
  go.disabled = true;
  go.textContent = '准备中…';
  try {
    const r = await window.zt.installUpdate();
    if (!r.ok) {
      toast(r.error || '更新失败', r.cancelled ? '' : 'bad');
      renderUpdate();
      return;
    }
    toast('下载完成，正在替换文件并重启…', 'ok');
  } catch (e) {
    toast(String(e.message || e), 'bad');
    renderUpdate();
  }
}

async function cancelUpdateDownload() {
  const button = $('ub-cancel');
  if (button.disabled) return;
  button.disabled = true;
  try {
    const r = await window.zt.cancelUpdate();
    if (!r.ok) {
      toast(r.error || '取消下载失败', 'bad');
      renderUpdate();
    }
  } catch (e) {
    toast(String(e.message || e), 'bad');
    renderUpdate();
  }
}

function renderAll() {
  renderStatus();
  renderUpdate();
  syncPin();
  $('sort-mode').value = S.cfg.sortMode || 'priority';
  if (DT.open) return;
  renderList();
  requestAnimationFrame(autoHeight);
}

/** 窗口高度跟着内容走，别留一大片空 */
function autoHeight() {
  // 弹层打开时窗口尺寸由弹层自己定，别让列表把它缩回去
  if (!$('modal').hidden || !$('task-modal').hidden || !$('bug-modal').hidden) return;
  if (DT.open) {
    window.zt.resize(600);
    return;
  }
  const list = $('list');
  const style = getComputedStyle(list);
  let content = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
  for (const child of list.children) content += child.offsetHeight;
  content += (list.children.length - 1) * parseFloat(style.rowGap);
  const chrome = document.querySelector('.shell').offsetHeight - list.clientHeight;
  window.zt.resize(Math.ceil(content + chrome));
}

/* ---------------- 动作 ---------------- */

function spin(on) {
  S.spinning = on;
  $('btn-refresh').classList.toggle('spin', on);
}

async function doRefresh() {
  if (S.spinning) return;
  spin(true);
  try {
    const r = await window.zt.refresh();
    apply(r);
  } finally {
    spin(false);
  }
}

function apply(payload) {
  if (!payload) return;
  const identityChanged = payload.config && ['baseUrl', 'account', 'urlMode', 'revision'].some(key => payload.config[key] !== S.cfg[key]);
  if (identityChanged) {
    // Old record IDs/intent belong to the previous connection, not the new one.
    if (pending) window.zt.setTaskDialogOpen(false);
    pending = null; taskDialogSeq++;
    bugPending = null; bugDialogSeq++;
    $('task-modal').hidden = true;
    $('bug-modal').hidden = true;
    DT.open = false; DT.request++; DT.data = null; DT.id = 0;
    $('detail').hidden = true;
    $('dt-foot').hidden = true;
    $('list').hidden = false;
    $('tabs').hidden = false;
  }
  if (payload.config) S.cfg = payload.config;
  if (payload.state) S.st = payload.state;
  if (payload.update) S.up = payload.update;
  S.items = Array.isArray(S.st.items) ? S.st.items : [];
  renderAll();
  if (S.cfg.baseUrl && !S.cfg.account && !$('modal').hidden) {
    /* noop */
  }
}

function syncPin() {
  $('btn-pin').classList.toggle('pinned', Boolean(S.cfg.alwaysOnTop));
  $('btn-pin').title = S.cfg.alwaysOnTop ? '已置顶（点击取消）' : '窗口置顶';
}

/* ---------------- 设置 ---------------- */

function syncPreviewSettings() {
  const panel = $('f-displayMode').value === 'panel';
  $('f-previewMode').disabled = panel;
  $('f-previewSide').disabled = panel || $('f-previewMode').value === 'off';
}

function openSettings() {
  $('f-baseUrl').value = S.cfg.baseUrl || '';
  $('f-account').value = S.cfg.account || '';
  $('f-password').value = '';
  $('f-intervalSec').value = S.cfg.intervalSec || 180;
  $('f-urlMode').value = S.cfg.urlMode || 'path';
  $('f-alwaysOnTop').checked = Boolean(S.cfg.alwaysOnTop);
  $('f-autoLaunch').checked = Boolean(S.cfg.autoLaunch);
  $('f-autoUpdate').checked = S.cfg.autoUpdate !== false;
  $('f-previewMode').value = S.cfg.previewMode;
  $('f-previewSide').value = S.cfg.previewSide || 'left';
  $('f-displayMode').value = S.cfg.displayMode || 'ball';
  syncPreviewSettings();
  updateNote('');
  // 后台已经探到新版本的话，打开设置就把话说清楚，别让人自己去猜
  if (S.up && S.up.hasUpdate && S.up.latest) {
    updateNote(`发现新版本 ${S.up.latest}，点窗口底部的「更新」就能装`);
  } else if (S.up && S.up.error) {
    updateNote(S.up.error, 'fail');
  }
  renderUpdate();
  $('test-result').hidden = true;
  updateBaseHint();
  $('modal').hidden = false;
  // 设置面板比列表高不少，临时把窗口撑开，别让「保存」掉到滚动区外面
  window.zt.resize(660);
  $('f-baseUrl').focus();
}

function guessBase(raw) {
  let s = String(raw || '').trim();
  if (!s) return '';
  if (!/^https?:\/\//i.test(s)) s = `http://${s}`;
  try {
    const u = new URL(s);
    const segs = u.pathname.split('/').filter(Boolean);
    if (segs.length && /\.(php\d?|html?)$/i.test(segs[segs.length - 1])) segs.pop();
    return `${u.protocol}//${u.host}${segs.length ? `/${segs.join('/')}` : ''}`;
  } catch {
    return s;
  }
}

function updateBaseHint() {
  const hint = $('base-hint');
  const raw = $('f-baseUrl').value.trim();
  if (!raw) {
    hint.classList.remove('bad');
    hint.textContent = '只填到端口/部署目录，index.php 会自动去掉';
    return;
  }
  const base = guessBase(raw);
  const fixed = base !== raw.replace(/\/+$/, '');
  hint.classList.toggle('bad', fixed);
  hint.textContent = fixed ? `会按这个地址连：${base}/api.php/v1/tokens` : `POST ${base}/api.php/v1/tokens`;
}

function closeSettings() {
  $('modal').hidden = true;
  $('f-password').value = '';
  requestAnimationFrame(autoHeight);
}

function readForm() {
  return {
    baseUrl: $('f-baseUrl').value.trim(),
    account: $('f-account').value.trim(),
    password: $('f-password').value,
    intervalSec: Math.max(30, Number($('f-intervalSec').value) || 180),
    urlMode: $('f-urlMode').value,
    alwaysOnTop: $('f-alwaysOnTop').checked,
    autoLaunch: $('f-autoLaunch').checked,
    autoUpdate: $('f-autoUpdate').checked,
    previewMode: $('f-previewMode').value,
    previewSide: $('f-previewSide').value,
    displayMode: $('f-displayMode').value,
  };
}

async function testConn() {
  const btn = $('btn-test');
  const box = $('test-result');
  btn.disabled = true;
  box.hidden = false;
  box.classList.remove('fail');
  box.textContent = '正在连…';
  try {
    const r = await window.zt.testConfig(readForm());
    if (r.ok) {
      box.textContent = `连上了 · ${r.ms}ms · ${r.baseUrl}`;
    } else {
      box.classList.add('fail');
      box.textContent = r.error || '连接失败';
    }
  } catch (e) {
    box.classList.add('fail');
    box.textContent = String(e && e.message ? e.message : e);
  } finally {
    btn.disabled = false;
  }
}

async function saveSettings() {
  const btn = $('btn-save');
  const result = $('test-result');
  btn.disabled = true;
  btn.textContent = '保存中…';
  result.hidden = true;
  try {
    const r = await window.zt.saveConfig(readForm());
    if (r && r.ok === false) {
      result.classList.add('fail');
      result.hidden = false;
      result.textContent = r.error || '保存失败，请重试。';
      return;
    }
    closeSettings();
    apply(r);
  } catch (e) {
    result.classList.add('fail');
    result.hidden = false;
    result.textContent = e?.message || '保存失败，请重试。';
  } finally {
    btn.disabled = false;
    btn.textContent = '保存并刷新';
  }
}

/* ---------------- 初始化 ---------------- */

function bind() {
  $('btn-refresh').addEventListener('click', doRefresh);
  $('sort-mode').addEventListener('change', async () => {
    S.cfg.sortMode = $('sort-mode').value;
    renderAll();
    apply(await window.zt.saveConfig({ sortMode: S.cfg.sortMode }));
  });
  $('btn-set').addEventListener('click', openSettings);
  $('btn-settings-link').addEventListener('click', openSettings);
  $('btn-hide').addEventListener('click', () => window.zt.minimize());
  $('btn-pin').addEventListener('click', async () => {
    const on = await window.zt.togglePin();
    S.cfg.alwaysOnTop = on;
    syncPin();
  });

  $('btn-close-modal').addEventListener('click', closeSettings);
  $('btn-test').addEventListener('click', testConn);
  $('btn-save').addEventListener('click', saveSettings);
  $('f-baseUrl').addEventListener('input', updateBaseHint);
  $('f-displayMode').addEventListener('change', syncPreviewSettings);
  $('f-previewMode').addEventListener('change', syncPreviewSettings);

  $('dt-back').addEventListener('click', closeDetail);
  $('dt-copy').addEventListener('click', async () => {
    if (!DT.data) return;
    try {
      const title = DT.kind === 'bug' ? DT.data.title : DT.data.name;
      const r = await window.zt.copyUrl(detailUrl(), title);
      toast(r.ok ? '标题和链接已复制' : r.error, r.ok ? 'ok' : 'bad');
    } catch {
      toast('复制失败，请重试', 'bad');
    }
  });
  $('dt-open').addEventListener('click', () => {
    if (DT.data) window.zt.open(detailUrl());
  });
  // 描述里的链接不要抢走挂件本身
  $('dt-body').addEventListener('click', (e) => {
    const a = e.target.closest && e.target.closest('a[href]');
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute('href');
    if (href && /^https?:/i.test(href)) window.zt.open(href);
  });

  $('modal').addEventListener('click', (e) => {
    if (e.target === $('modal')) closeSettings();
  });

  $('tm-close').addEventListener('click', closeTaskAction);
  $('tm-cancel').addEventListener('click', closeTaskAction);
  $('tm-ok').addEventListener('click', confirmTaskAction);
  $('tm-user-search').addEventListener('input', renderTaskAssignees);
  $('tm-assignee').addEventListener('change', selectTaskAssignee);
  $('task-modal').addEventListener('click', (e) => {
    if (e.target === $('task-modal')) closeTaskAction();
  });

  $('bm-close').addEventListener('click', closeBugAction);
  $('bm-cancel').addEventListener('click', closeBugAction);
  $('bm-ok').addEventListener('click', confirmBugAction);
  $('bug-modal').addEventListener('click', (e) => {
    if (e.target === $('bug-modal')) closeBugAction();
  });

  $('tabs').addEventListener('click', (e) => {
    const t = e.target.closest('.tab');
    if (!t) return;
    S.filter = t.dataset.filter;
    for (const b of $('tabs').children) b.classList.toggle('active', b === t);
    renderList();
    requestAnimationFrame(autoHeight);
  });

  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      if (!$('task-modal').hidden) return closeTaskAction();
      if (!$('bug-modal').hidden) return closeBugAction();
      if (!$('modal').hidden) return closeSettings();
      if (DT.open) return closeDetail();
    }
    if (e.key === 'F5') {
      e.preventDefault();
      doRefresh();
    }
  });

  window.zt.onState((s) => {
    S.st = s;
    S.items = Array.isArray(s.items) ? s.items : [];
    renderAll();
  });
  window.zt.onOpenSettings(openSettings);
  window.zt.onOpenItem(async (item) => {
    closeSettings();
    closeTaskAction();
    closeBugAction();
    await openDetail(item);
  });

  // 更新相关
  $('btn-check-update').addEventListener('click', checkUpdateManual);
  $('ub-go').addEventListener('click', doInstallUpdate);
  $('ub-cancel').addEventListener('click', cancelUpdateDownload);
  $('ub-close').addEventListener('click', () => {
    S.upDismissed = true;
    renderUpdate();
    requestAnimationFrame(autoHeight);
  });
  window.zt.onUpdate((s) => {
    if (s.hasUpdate && s.latest !== S.up?.latest) S.upDismissed = false;
    S.up = s;
    renderUpdate();
    requestAnimationFrame(autoHeight);
  });
  window.zt.onOpenUpdate(openUpdate);
}

(async function init() {
  bind();
  try {
    const boot = await window.zt.boot();
    apply(boot);
    const q = new URLSearchParams(location.search);
    if (boot.setup || q.has('setup') || !boot.config.baseUrl) openSettings();
  } catch (e) {
    $('status').textContent = `启动异常：${e.message || e}`;
  }
})();
