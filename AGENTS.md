# 仓库工作指南

适用于本仓库所有目录。先阅读本文件、`README.md`、`package.json`、相关源码及 `.github/workflows/release.yml`。如果后续出现更深层 `AGENTS.md` 或 `.agents/skills/`，再读取与任务相关的指导。不要把历史提交说明当作当前实现。

## 项目与代码地图

Windows x64 绿色版使用 Rust + Tauri 2、系统 WebView2 和原生 HTML/CSS/JavaScript。桌面和独立 stdio MCP 复用 `zentao_core`。Node.js 仅用于开发工具、打包、测试和发布。

| 路径 | 职责 |
| --- | --- |
| `rust/src/main.rs`、`brief.rs` | stdio MCP 默认四项只读工具，可选六项写操作。`--report` 生成只读本地快照与变化简报 |
| `rust/src/client.rs`、`scan.rs`、`report.rs`、`settings.rs` | 共享认证、查询、本人指派与并行团队分工校验、分页统计和 Windows DPAPI 配置 |
| `rust/src/actions.rs`、`details.rs` 及同名子目录 | 写前检查、防重和回查、详情、图片和附件 |
| `rust/desktop/src/main.rs`、`session.rs` | 桌面命令、连接隔离、轮询、配置、自启和系统打开入口 |
| `rust/desktop/src/windows.rs`、`windows/` | 悬浮球、面板、预览、托盘、窗口生命周期和多屏定位 |
| `rust/desktop/src/update.rs`、`update/` | GitHub 版本查询、包选择、校验和 Windows 替换回滚助手 |
| `rust/desktop/build.rs`、`bridge.js`、`tauri.conf.json` | 构建界面资源、桥接、CSP 和窗口权限 |
| `renderer/index.html`、`app.js`、`style.css`、`item-order.js` | 主界面、排序、列表、详情、设置和操作弹窗 |
| `renderer/floating-*`、`renderer/image-preview.*` | 悬浮球、常驻待办范围与滚动预览和详情大图预览 |
| `start.cmd`、`scripts/pack-rust.mjs` | 启动绿色版、编译两个 EXE，在 `dist/rust/` 生成绿色包和更新清单 |
| `scripts/release.mjs`、`release-notes.mjs`、`release-notify.mjs`、`notify-release.mjs`、`ship.mjs` | 版本说明、正式发布、企微通知、手动补发和版本提交推送 |
| `scripts/make-icon.mjs`、`assets/` | 图标生成与图标资源 |
| `probe.mjs`、`zentao.config.example.json` | 独立真实接口探测工具及模板，与应用配置分离 |
| `test/`、`test/fixtures/` | 本地 HTTP、stdio、简报、界面、WebView2、打包更新、回滚与模拟发布 |

## 构建与验证

- 目标为 Windows x64 MSVC，使用稳定版 Rust、Visual Studio C++ 构建工具、WebView2 Runtime 和 Node.js 22 或更新版本。保留两个 Cargo.lock 和 package-lock.json。使用 `npm ci`，不手工重写锁文件或随意改变依赖范围。
- 按 CI 顺序执行 `npm ci`、`npm run pack`、`npm test`。`pack` 用 `cargo build --release --locked -j 1` 依次编译两个程序。发生变化的 EXE 可能被运行中的桌面或 MCP 会话占用，打包前先确认运行位置。不要清空 `dist/`、覆盖用户文件或强制终止其他客户端。
- `npm test` 依次执行两套 Rust 单测和串行 Node 用例。MCP 可用 `ZENTAO_MCP_BIN` 指定测试程序，绿色版测试可用 `ZENTAO_RUST_DIR` 指定解压后的程序目录。Windows UI Automation 需要交互桌面。非 Windows 平台跳过不代表通过。
- `ZENTAO_WIDGET_HOME` 隔离配置、自启、单实例和部分系统操作，禁用更新。测试还须用本地 HTTP fixture 和独立 WebView2 用户目录，禁止接入真实账号跑写操作。改动界面或窗口时验证重复点击、取消/关闭、详情返回、刷新、设置、模式切换、托盘恢复和多屏边界。无法实际验收时明确说明。
- Rust 改动按两个 manifest 分别执行 `cargo fmt --manifest-path <路径> -- --check` 和 `cargo clippy --release --locked -j 1 --manifest-path <路径> --no-deps --all-targets -- -D warnings`。JS 使用 `node --check <文件>` 检查语法，另行验证行为。保持 `.cjs` 和 `.mjs` 边界，JS 沿用两空格、单引号和分号，避免重排无关代码。
- `npm start` 和 `start.cmd` 会启动实际挂件，可能连接真实禅道。`npm run icon` 改写图标资源。`npm run probe` 可能创建或读取本地配置、访问真实服务并输出业务数据。只在任务需要且有授权时执行。probe 仅认 Token 响应 200，主客户端接受 200/201。
- 只检查发布逻辑可用 `node --test test/release-notify.test.mjs test/release-publish.test.mjs`，请求均为替身。不要用真实发布命令验证普通改动。
- 只修改相关文件。代码行为变化写入 `CHANGELOG.md` 的「未发布」，命令、配置和功能边界变化同步 README，架构或验证约定变化同步本文件。交付时分清已通过、失败、跳过和未运行的验证，标明环境和限制。

## 权限、配置与外部内容

- 网络、文件、托盘和系统打开由 Rust 控制。界面通过 `bridge.js` 的 `window.zt`、`window.ztPreview` 和 `window.ztImage` 请求专用命令。限制窗口标签、导航、新窗口、事件能力和 CSP。禁止暴露通用命令执行或任意文件通道。
- 界面传入的 URL、路径、名称、编号、动作、配置补丁均不可信。校验来源、类型、范围、权限和连接版本。打开附件须回查记录及归属，只采用服务端文件名并清洗，校验缓存位置和文件类型，禁止带 Token 重定向。保留失败清理和错误提示。测试时替换系统打开能力。
- 服务端富文本需要清洗，图片限制同源和大小。防止脚本、伪协议、非预期导航和凭据泄漏。链接只交受控 HTTP/HTTPS 系统浏览器入口。
- 默认配置仅在 `%APPDATA%/zentao-widget-rust/config.json`，密码用 Windows DPAPI 保护，界面只接收是否已保存。MCP 可用 `ZENTAO_MCP_CONFIG` 指定绝对路径。根目录 `zentao.config.json` 仅供 probe。不要自行迁移或删除用户数据。
- MCP 默认只读。显式授权后才可为指定会话启用 `ZENTAO_MCP_ALLOW_WRITE=1`。真实写操作须明确限定对象与动作，不自动重发结果未知的请求。不用真实任务或缺陷做自动化写入验证。
- 只用占位值或 fixtures。保持 `.gitignore` 对配置和产物的排除。不得提交本机配置、缓存、截图、安装产物、真实密码、Token、内网地址、webhook、请求头或完整用户数据。不要读取无关凭据或绕过认证。

## 提交与发布

- 只有明确授权时才能推送、发版、运行工作流或发送企微通知。保留更新源、运行时、平台、架构、版本、大小、摘要、回滚和发布状态核对。`release.yml` 在 `main` 的 `release:` 提交或手动运行时执行发布任务，普通 PR 不自动运行。
- `npm run release` 默认构建后发布。`npm run ship` 默认升版本、`git add -A`、提交、推送再发布，无令牌也可能提交推送。`--no-push` 不禁止后续发布，`--dry` 才只打印计划。`notify-release.yml` 和 `scripts/notify-release.mjs` 会修改已有正式版的说明并发送消息。
- 只提交已审核范围内的文件。使用描述性提交信息，纯文档用 `docs:` 等，不用 `release:` 或改版本触发发布。核对分支、提交和检查状态后再报告。需要 PR 时默认草稿，不自行合并、部署或启用自动合并。
- 当前无 LICENSE，未经维护者决定不要加入或假定许可证。
