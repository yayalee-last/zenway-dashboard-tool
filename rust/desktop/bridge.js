// Loaded only in the Tauri build. No Node or browser extension is required.
(() => {
  'use strict';
  const { invoke } = window.__TAURI__.core;
  const listen = (name, fn) => window.__TAURI__.event.listen(name, e => fn(e.payload));
  const windowAction = (action, payload = null) => invoke('window_action', { action, payload });
  const fail = error => ({ ok: false, error: String(error) });
  const page = location.pathname.split('/').pop();

  if (page === 'floating-preview.html') {
    window.ztPreview = {
      onItems: async fn => {
        await listen('preview-items', fn);
        await windowAction('preview-ready');
      },
      openItem: item => windowAction('preview-open', item),
    };
    return;
  }
  if (page === 'image-preview.html') {
    window.close = () => windowAction('close-image');
    window.ztImage = {
      onImage: async fn => {
        await listen('image-content', fn);
        const src = await invoke('image');
        if (src) fn(src);
      },
    };
    return;
  }
  document.addEventListener('mousedown', e => {
    if (e.button === 0 && e.target.closest('.titlebar, .ball') && !e.target.closest('button, input, select, a')) {
      e.preventDefault();
      windowAction('drag');
    }
  });
  if (page === 'floating-ball.html') return;

  let revision = 0;
  let pinned = true;
  const listeners = [];
  const on = (name, fn) => listeners.push(listen(name, fn));
  function applyConfig(data) {
    revision = data.config.revision;
    pinned = data.config.alwaysOnTop;
    document.getElementById('f-password').placeholder = data.config.hasPassword ? '已保存，留空不变' : '请输入密码';
    return data;
  }
  function saveConfig(patch) {
    return invoke('save_config', { patch }).then(applyConfig).catch(fail);
  }
  function detail(kind, id) {
    return invoke('detail', { kind, id, revision }).then(data => ({ ok: true, [kind]: data })).catch(fail);
  }
  function action(kind, request) {
    return invoke('change_record', { kind, request, revision });
  }
  function installMcpPanel(path) {
    const panel = document.createElement('details');
    panel.className = 'mcp-setup';
    panel.innerHTML = `<summary>AI 接入 · MCP <span></span></summary>
      <p>将配置复制到 AI 客户端，重启客户端即可查询我的任务和缺陷。定时分析由客户端执行。</p>
      <div class="row"><button type="button" class="btn ghost" data-format="json">复制 JSON</button>
      <button type="button" class="btn ghost" data-format="toml">复制 Codex 配置</button></div>`;
    const status = panel.querySelector('span');
    status.textContent = path ? '可用 · 默认只读' : '未找到程序';
    if (path) panel.title = path;
    else panel.querySelector('p').textContent = '将 zentao-mcp.exe 放在挂件同目录，重启挂件后再复制。';
    for (const button of panel.querySelectorAll('button')) {
      button.disabled = !path;
      button.addEventListener('click', async () => {
        try {
          await invoke('copy_mcp', { format: button.dataset.format });
          status.textContent = '配置已复制';
        } catch (error) { status.textContent = String(error); }
      });
    }
    document.querySelector('#modal .ver-line').before(panel);
  }
  window.zt = {
    async boot() {
      await Promise.all(listeners);
      const data = applyConfig(await invoke('boot'));
      installMcpPanel(data.mcp);
      return data;
    },
    refresh: () => invoke('reload').then(applyConfig),
    testConfig: patch => invoke('test_config', { patch }).catch(fail),
    saveConfig,
    open: url => invoke('external', { url }).catch(fail),
    previewImage: src => invoke('image', { src }).catch(fail),
    copyUrl: (url, copyTitle) => invoke('external', { url, copyTitle }).catch(fail),
    openAttachment: request => invoke('attachment', { ...request, revision }).catch(fail),
    taskDetail: id => detail('task', id),
    bugDetail: id => detail('bug', id),
    taskAssignees: id => invoke('assignees', { id, revision }).then(users => ({ ok: true, users })).catch(fail),
    taskAction: request => action('task', request),
    bugAction: request => action('bug', request),
    minimize: () => windowAction('hide'),
    resize: height => windowAction('resize', height),
    setTaskDialogOpen: open => windowAction('dialog', open),
    togglePin: async () => {
      await saveConfig({ alwaysOnTop: !pinned });
      return pinned;
    },
    checkUpdate: () => invoke('updater', { action: 'check' }),
    installUpdate: () => invoke('updater', { action: 'install' }),
    cancelUpdate: () => invoke('updater', { action: 'cancel' }),
    onState: fn => on('state', fn),
    onOpenSettings: fn => on('open-settings', fn),
    onOpenItem: fn => on('open-item', fn),
    onUpdate: fn => on('update', fn),
    onOpenUpdate: fn => on('open-update', () => {
      fn();
      if (document.getElementById('modal').hidden) document.getElementById('btn-settings-link').click();
      document.getElementById('btn-check-update').click();
    }),
  };
  on('refresh', () => window.zt.refresh());
  document.addEventListener('DOMContentLoaded', () => {
    const modals = [...document.querySelectorAll('.modal')];
    const observer = new MutationObserver(() => windowAction('dialog', modals.some(m => !m.hidden)));
    modals.forEach(m => observer.observe(m, { attributes: true, attributeFilter: ['hidden'] }));
  });
})();
