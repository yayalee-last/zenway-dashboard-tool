# 变更记录

以下按 Git 提交和现有版本标签倒序整理，日期采用提交的 UTC 日期。此文件不是测试报告，也不将提交记录等同于已下载验证的发行包；早期未打标签的开发阶段单独列出。历史提交中重复使用的版本号合并在相应条目下。

## 未发布

## [0.3.30](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.29...v0.3.30) — 2026-12-29

### 新增

- MCP 查询任务和缺陷时可在后台读取正文及备注截图、查看近期动态、按需缓存附件，无需操作桌面挂件或浏览器。

### 更新提示

- 原有 MCP 配置和默认只读权限保持不变。使用禅道 MCP 的用户请先断开连接，在挂件底部点击「更新」，安装完成后重新连接。

## [0.3.29](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.28...v0.3.29) — 2026-12-29

### 修复

- 修复未开始的个人任务同时显示「开始」和「完成」的问题。挂件和 MCP 恢复个人任务先开始、再完成的流程。禅道允许时，仍可直接完成本人未开始的并行团队分工。

### 更新提示

- 在挂件底部点击「更新」即可安装。如果有会话正在使用同目录的 `zentao-mcp.exe`，请先断开这些会话，更新后再连接。

## [0.3.28](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.27...v0.3.28) — 2026-12-28

### 更新内容

- 修复并行团队任务出现在待办中却不能完成的问题。挂件和 MCP 按本人分工显示状态与工时，提交后核对本人分工。未开始的任务也可以直接点击「完成」。
- 悬浮球常驻待办可选不显示、前三条（默认）或全部待办。保留旧版开关状态和左右位置偏好，长列表支持滚动。

### 更新提示

- 完成团队分工时，弹窗会预填你个人的剩余工时，请按实际消耗修改后再确认。其他成员的分工仍由他们各自完成。
- Rust 版可在挂件内更新。如果正在使用禅道 MCP，请先断开相关会话，更新后再连接。

## [0.3.27](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.26...v0.3.27) — 2026-12-28

### 修复

- 修复任务和缺陷动态中看不到备注附件的问题。现在可以在对应备注下点击文件名打开视频、文档等附件，只有附件的备注也能显示。

使用 Rust 版 v0.3.26 可直接在挂件底部点击「更新」。如有会话正在使用同目录的 `zentao-mcp.exe`，请先断开这些会话。

## [0.3.26](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.25...v0.3.26) — 2026-12-15

### 从旧版切换

**Electron 旧版无法通过挂件内的「更新」升级到本版。请手动切换一次。**

1. 如果旧版开启了开机自启，请先在旧版设置中关闭并保存，再从托盘退出旧挂件。
2. 下载 `ZentaoWidget-rust-win32-x64.zip`，完整解压到新的可写目录。不要覆盖旧版目录。运行需要 Windows x64 和 WebView2 Runtime。
3. 打开 `ZentaoWidget/ZentaoWidget.exe`，重新填写禅道地址、账号和密码，按需开启自启。新版不会读取旧版的明文密码。确认待办显示正常后，再清理旧程序和旧快捷方式。

**以后可以直接在 Rust 挂件内检查并安装更新。** 请保留同目录的 `zentao-mcp.exe` 和 `rust-package.json`。使用了 MCP 的用户在更新前请先断开相关会话。`ZentaoWidget-rust-update.json` 供挂件自动读取，无需手动下载。

### 本次更新

- 桌面程序切换到 Rust + Tauri 2，保留悬浮球、前三条预览、常驻面板、任务与缺陷操作、图片预览和附件功能。
- 设置保存到 `%APPDATA%/zentao-widget-rust/`，密码由当前 Windows 用户的 DPAPI 保护。更新前检查版本和平台，替换文件前后都核对 SHA-256。替换或启动失败时尝试回滚。
- 设置中新增「AI 接入」，可复制 MCP 客户端配置。默认只读，可查询本人待办、工时和延期风险。`zentao-mcp.exe --report` 可生成本机简报，比较前后两次完整查询的变化。

## [0.3.25](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.24...v0.3.25) — 2026-11-17

### 修复

- 更新成功及失败回滚后，以正常窗口方式重启挂件，避免隐藏启动标志导致首次图片预览不显示；更新助手仍在后台隐藏运行。

从旧版自动升级到本版时，本次重启仍由旧助手执行；升级后请从托盘退出并手动打开一次，之后的更新使用修复后的启动方式。

## [0.3.24](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.23...v0.3.24) — 2026-11-17

### 新增

- 在任务详情确认「完成」成功后自动返回最外层列表，保留当前分类；失败或取消时保留原详情。

## [0.3.23](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.22...v0.3.23) — 2026-11-17

### 新增

- 任务和缺陷详情中的图片可点击打开应用内大图预览，复用已加载图片，支持缩放、适应窗口、原始尺寸、最大化和 Esc 关闭；重复点击复用同一窗口，图片链接不再跳转系统浏览器。

## [0.3.22](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.21...v0.3.22) — 2026-11-16

### 修复

- 修复悬浮球意外关闭后进程仍在、浮球和预览消失且无法正常恢复的问题；重建浮球与预览，保留面板显示状态和任务弹窗驻留，正常退出或主动清理时不重建。

## [0.3.21](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.20...v0.3.21) — 2026-11-11

### 修复

- 修复任务、快速指派及缺陷操作在请求未结束时关闭并重开弹窗，旧请求结束后仍显示「处理中」的问题；同步成功、明确失败与结果未知的结果，保留新输入、防重复提交及连接隔离。成功后阻止使用旧表单再次提交，关闭弹窗查看最新详情。
- 任务和缺陷操作完成详情回查后立即返回结果，个人待办列表在后台刷新，避免全量列表读取拖延操作结果和在途锁释放。

## [0.3.20](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.19...v0.3.20) — 2026-11-10

### 修复

- 任务和缺陷写请求至少等待 60 秒，减少服务端处理较慢时被默认 15 秒提前中断；超时、断线或响应异常后只读回查一次，确认目标状态及指派人后才提示成功。无法确认时继续阻止重试，不自动重发写请求；响应正文读取超时也纳入同一处理流程。

## [0.3.19](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.18...v0.3.19) — 2026-11-09

### 修复

- 任务和缺陷附件在服务端文件信息未变、本地副本存在且大小一致时复用上次下载，应用重启后仍可复用；文件信息变化、副本丢失或大小不符时重新下载。保留每次打开前的权限与归属回查，隔离不同连接与账号的缓存，合并并发下载，并阻止连接切换后的旧请求打开文件。
- 修复浮球或面板销毁后，排队中的预览点击仍访问原生窗口并触发 `Object has been destroyed` 的异常；补充销毁后 IPC 回归，并让窗口测试等待所选详情实际打开。

## [0.3.18](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.17...v0.3.18) — 2026-11-03

### 新增

- 任务详情支持点击「指派给」快速指派，按姓名或账号搜索人员，确认后提交；已完成及参考任务也可使用，保留参考任务的开始/完成/关闭限制。指派后回查负责人和状态，刷新详情及个人待办，复用防重复提交与结果未确认保护。

## [0.3.17](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.16...v0.3.17) — 2026-11-02

### 新增

- 任务和缺陷详情右上角新增复制按钮，以「标题 + 换行 + URL」格式复制当前记录，地址与旁边浏览器按钮相同，并提示复制结果。

### 修复

- 开始任务时，原剩余工时为 0 或未设置默认填入 72 小时，避免直接确认默认值后意外完成；保留已有正数、手动修改工时及完成任务流程。

## [0.3.16](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.15...v0.3.16) — 2026-10-29

### 修复

- 更新下载连续 30 秒无数据时超时退出，支持手动取消；取消或失败后恢复可下载状态，允许重新下载。下载完成进入安装准备后停止提供取消。
- 更新检查、元数据和安装包下载在 GitHub 直连失败后，自动通过 GH-Proxy 公共代理尝试一次；保留超时、手动取消及包校验，仅转发本项目公开更新地址，提供完整包备用下载链接。

## [0.3.15](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.14...v0.3.15) — 2026-10-28

### 修复

- 任务和缺陷操作防止连续点击、关闭后重开导致重复提交；旧请求的响应不会干扰新打开的弹窗或详情。
- 操作后必须回查确认目标状态才提示成功；状态未确认时提示核对，读取最新详情后再操作。写请求不自动重发，保留剩余工时为 0 时开始并直接完成等现有流程。
- 切换禅道连接时清除旧列表和详情，隔离旧请求与 Token；加固对象编号、动作参数及 REST 请求范围校验，禁止携带 Token 的请求跟随重定向，并限制错误提示中的敏感内容。


## [0.3.14](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.13...v0.3.14) — 2026-10-28

### 修复

- 任务开始、完成和关闭弹窗打开或提交失败时保持显示；取消、关闭、Esc、遮罩或提交成功后恢复正常收起。关闭确认框保留较高的列表/详情窗口，短列表才增高。
- 修复浮球或主面板销毁后仍执行回调造成的循环主进程异常；清理指针轮询、延迟收起和位置保存，并支持重复退出清理。
- 兼容禅道 22.6 开始任务时剩余工时为 0 直接完成的结果，按实际已完成状态提示成功，保留其他异常状态校验。
- 修复禅道 22.6 关闭请求缺少 comment，导致返回 HTTP 200 却未实际关闭的问题；继续回查已关闭状态后才提示成功。

### 发布与验证

- 正式发布从 CHANGELOG 对应版本提取完整说明，企微通知附本次更新及下载链接；缺失说明时停止，长正文保留摘要及完整说明链接。支持手动补全旧版说明并单次补发，不重新打包或创建版本。
- Windows 确认框回归窗口对齐正式面板配置并严格校验高度；发布 CI 纳入子任务与权限保护等全部 9 个测试文件，同步验证命令。

## [0.3.13](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.12...v0.3.13) — 2026-10-28

### 修复

- 父任务展开和任务详情展示本次接口可见的所有子任务（包含其他负责人），显示负责人、状态、剩余工时及「我/参考」标记；不将参考条目并入首页个人待办或计数。
- 点击列表展开的子任务直接在挂件内打开详情，保留参考任务只读限制；可返回列表或从详情底部打开禅道网页。
- 兼容字符串/用户对象负责人、数组/ID 对象子任务及已知父任务标记；缺失、异常或不完整的子任务数据明确提示，不再误报为空。缺少父任务标记时提供按需查看入口，不逐条自动抓详情。
- 他人或负责人无法确认的任务详情只读；任务写操作在主进程校验来源、ID/动作并重新核对当前负责人，拒绝伪造前端标记或写前回查时已不再指派给自己的请求，保留自己任务的开始/完成/关闭及父任务导航。
- 新增隔离的实际 IPC handler/renderer fixtures，覆盖可见子任务、空/缺失/异常响应、负责人和操作保护、重复展开/返回及个人计数边界。

### 文档

- 补充 README：启动、两种配置文件、功能边界、Windows 打包/更新、验证命令与安全注意事项。
- 新增根目录 AGENTS.md：代码地图、开发和验证约定、凭据及真实接口操作边界。
- 根据已有 Git 历史建立本变更记录。

## [0.3.12](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.11...v0.3.12) — 2026-10-27

- 已完成任务增加关闭入口及确认操作；支持保存按等级/已完成优先排序，排序栏只在「全部」分类显示，前三条预览使用相同排序（[07e01f4](https://github.com/yayalee-last/zenway-dashboard-tool/commit/07e01f478fb63db7eafd5a8542e51ff5f37e4251)）。
- 发布公开请求遇到异常时先核对真实 Release 状态，再决定后续通知；增加相关模拟回归用例（[5050eee](https://github.com/yayalee-last/zenway-dashboard-tool/commit/5050eee5760d2586e340f3f5a5ebe841141fab4c)）。

## [0.3.11](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.10...v0.3.11) — 2026-10-27

- 增加前三项待办预览、左右自动换边和悬浮球/常驻完整面板模式切换，移除「今天」分类。
- 修正常驻面板模式的悬浮球显隐，以及拖动后打开详情/设置的坐标保持；增加窗口回归用例。
- 正式版发布成功后，可通过 `WECOM_WEBHOOK_URL` 发送企微通知。
- 版本标签对应 [61ca762](https://github.com/yayalee-last/zenway-dashboard-tool/commit/61ca7621b28ab3fdea94f1af27024f947891007c)，功能改动在该版本范围内的前序提交中。

## [0.3.10](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.9...v0.3.10) — 2026-10-27

- 增加桌面悬浮球与悬停展开面板（[e83c136](https://github.com/yayalee-last/zenway-dashboard-tool/commit/e83c136c19b19fc9ad444877e55d12f7a352e6dc)）。

## [0.3.9](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.8...v0.3.9) — 2026-10-27

- 统一石墨灰与暖金界面、共享 SVG 图标、应用和托盘标识；列表高度按实际布局计算（[c8164ea](https://github.com/yayalee-last/zenway-dashboard-tool/commit/c8164ea1ae9abe99aeab608bffcdd01ff6f400e0)）。

## [0.3.8](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.7...v0.3.8) — 2026-10-27

- 开始任务前读取并保留原指派人，避免开始后任务从个人列表消失（[faa09f7](https://github.com/yayalee-last/zenway-dashboard-tool/commit/faa09f7bf892ae6670a00f1703ea8894d505e487)）。

## [0.3.7](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.6...v0.3.7) — 2026-10-27

- 按实际文件 ID 对象整理任务/缺陷附件，通过 Token 下载后交系统默认程序打开，补充读取、下载和打开失败提示及附件测试（[b1345a7](https://github.com/yayalee-last/zenway-dashboard-tool/commit/b1345a7238e4c731d792cbe22d2a607c3e2e5025)）。
- CI 提前准备 Electron 运行时，避免并行测试下载冲突；现有 `v0.3.7` 标签位于此后续提交（[5fc8017](https://github.com/yayalee-last/zenway-dashboard-tool/commit/5fc801724cdfbbbd751299b088cda7cec4ce7876)）。

## [0.3.6](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.5...v0.3.6) — 2026-10-27

- 修复更新检查使详情窗口突然缩小的问题（[d51cdd2](https://github.com/yayalee-last/zenway-dashboard-tool/commit/d51cdd272ac01d10f04f5f08af7ea6e7ae04c66b)）。

## [0.3.5](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.4...v0.3.5) — 2026-10-26

- 自动检查新版本的间隔调整为每 5 分钟，并显示更新提示（[d2282c3](https://github.com/yayalee-last/zenway-dashboard-tool/commit/d2282c36fcf39af9f06e2cf2246959a61a64ac48)）。

## [0.3.4](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.3...v0.3.4) — 2026-10-26

- 修复 Windows 窗口置顶失效，补充窗口恢复验证用例（[264c04a](https://github.com/yayalee-last/zenway-dashboard-tool/commit/264c04a51cf041e42d0c572e0867e59c651cd7de)）。

## [0.3.3](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.2...v0.3.3) — 2026-10-26

- 设置入口显示当前版本，便于核对更新（[b50b44d](https://github.com/yayalee-last/zenway-dashboard-tool/commit/b50b44df4744e239413689375245c9cb63d26c03)）。

## [0.3.2](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.1...v0.3.2) — 2026-10-26

- 引入运行时匹配时的应用小包更新及不匹配时的完整包回退；更新助手按 PID 限时等待，替换失败时回滚（[07c8d74](https://github.com/yayalee-last/zenway-dashboard-tool/commit/07c8d749e5580844af8ba9160045ea4131c46908)）。
- 修复 Windows 验证目录清理竞争，`v0.3.2` 标签位于该后续提交（[6606af0](https://github.com/yayalee-last/zenway-dashboard-tool/commit/6606af02fb4e52dd27cb7210a4e2d1e2f919907b)）。

## [0.3.1](https://github.com/yayalee-last/zenway-dashboard-tool/compare/v0.3.0...v0.3.1) — 2026-10-26

- 标题栏增加版本提醒入口（[30b73ce](https://github.com/yayalee-last/zenway-dashboard-tool/commit/30b73ce43243021321bddef8ede187d431b12aa3)）。

## [0.3.0](https://github.com/yayalee-last/zenway-dashboard-tool/tree/v0.3.0) — 2026-10-26

- 增加指派给自己的缺陷列表、详情、解决/关闭操作，以及登录 HTML 响应后的 Token 重取（[15c5c85](https://github.com/yayalee-last/zenway-dashboard-tool/commit/15c5c85c387424ef452ca1640f054a03d53945b2)）。
- 增强更新入口、加入一键发版脚本；随后迁移至 GitHub Releases 并启用自动发版（[b083fd9](https://github.com/yayalee-last/zenway-dashboard-tool/commit/b083fd92ef52fcc8ced25efd960c1fb2a428116e)）。

## 早期开发阶段（未建立对应版本标签）— 2026-10-26

- 初始 Electron 无边框桌面挂件、REST v1 Token 认证、个人任务聚合、详情和任务操作、托盘及设置（[2053c70](https://github.com/yayalee-last/zenway-dashboard-tool/commit/2053c70f9dda7fbe4db83545c0b672a792c20b58)）。
- 增加 Windows x64 绿色版打包、图标与版本资源，改进产物占用时的清理提示，并去除配置模板里的具体内网地址。
- 增加早期 Gitee Releases 自动更新；[4242f56](https://github.com/yayalee-last/zenway-dashboard-tool/commit/4242f563c1c9a15c6cbd1bde08b76f4dcb423c7b) 的提交记录了版本从 0.1.0 到 0.2.0 的调整。此项仅记录历史，不代表当前更新源仍为 Gitee。
