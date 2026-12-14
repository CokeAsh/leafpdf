# LeafPDF 项目规格 · 0.1.6

本文规定单文档阅读会话的可观察行为、资源边界和发布验收方法。安装命令和平台依赖见 [README](README.md)。版本以 [Cargo.toml](Cargo.toml) 为准。

## 1. 产品范围

用户可以在交互终端阅读本地 PDF、管道输入或 SSH 远端文件。图形协议保留页面版式，支持扫描页、图表和文字。键盘可以完成翻页、缩放、搜索和书签跳转，鼠标可以滚动、拖动及定位缩放中心。

每次启动只处理一份文档。程序不修改原件，不持久化阅读历史或搜索内容，不执行书签中的外部动作。当前范围不含编辑、批注、OCR、按命中位置高亮、密码交互和多文档标签页。

## 2. 启动接口和数据流

```text
leafpdf [OPTIONS] (FILE.pdf | [user@]host:path.pdf | -)
leafpdf --rex --full-quality report.pdf
leafpdf -P 223 "work:Documents/课程 说明.pdf"
ssh -T work 'cat report.pdf' | leafpdf -
```

| 参数 | 行为 |
| --- | --- |
| `-h`、`--help`、`-V`、`--version`、`--licenses` | 输出帮助、版本或内嵌的 libdeflate 许可后退出 |
| `--` | 下一参数按文件名解释 |
| `-P PORT`、`--port PORT` | 指定 1–65535 的 SSH 端口，要求远端路径 |
| `--protocol NAME`、`--protocol=NAME` | 取 auto、kitty、rex、iterm2、iterm、sixel、sixels、symbols |
| `--rex`、`--kitty`、`--iterm2`、`--sixel`、`--symbols` | 显式指定显示方式 |
| `--ssh`、`--full-quality` | 强制开启或关闭省流量编码，与文件来源独立 |

同类选项以最后一次设置为准。未指定端口时，已有本地文件优先，路径规范化后须为普通文件。Windows 盘符路径按本地路径处理。单独的 `-` 要求非交互标准输入。显示与输入使用控制终端，Unix 使用 `/dev/tty`，Windows 使用控制台句柄。

**本地读取远端文件**由 [source.rs](src/source.rs) 启动系统 OpenSSH。主机部分允许 ASCII 字母、数字及 `@._-`，不能以短横线开头。远端经 shell 引用路径后执行 cat，前导 `~/` 按登录目录处理。完整接收一次且 SSH 成功退出后才能打开。空输入、传输失败和非法端口返回错误。翻页或搜索不得再次下载。

管道和远端内容需要本地临时空间。Unix 独占创建权限为 0600 的文件，随即解除目录链接，经 Linux 的 `/proc/self/fd` 或 macOS 的 `/dev/fd` 访问。Windows 使用关闭时删除的临时文件。文件句柄须保持到后台渲染结束。下载没有固定容量上限。

**在 SSH 会话中运行**时，文件留在运行主机，客户端接收终端画面。非空的 `SSH_TTY`、`SSH_CONNECTION` 或 `SSH_CLIENT` 默认开启省流量模式。状态栏的 SSH 表示编码模式，不能据此判断文件来源。

## 3. 显示协议

优先级为显式参数、`LEAFPDF_PROTOCOL`、自动识别。auto 按下表顺序选择，未知协议参数报错。自动识别依赖环境标识，终端或多路复用器是否实际支持图形须由用户环境保证。

| 命中条件 | 输出与约束 |
| --- | --- |
| TERM 为 xterm-rex、xterm-kitty、xterm-ghostty，或 TERM_PROGRAM 为 rex、kitty、ghostty，或存在非空 REX_BLOCK、REX_SESSION、KITTY_WINDOW_ID | Kitty Graphics，PNG 原始分片最多 3072 字节，Base64 后最多 4096 字节。正文复用图片 ID，静默传输，侧栏使用独立 ID |
| TERM_PROGRAM 为 iterm.app、iterm2、wezterm，或存在非空 ITERM_SESSION_ID、WEZTERM_PANE | iTerm2 内联 PNG，超过 750000 字节按块发送 |
| TERM_PROGRAM 为 apple_terminal，或手动选 symbols | 字符预览。Linux 优先使用 Chafa，缺失或返回失败时使用内置灰度半块；其他平台直接使用内置实现 |
| 其他自动识别结果 | Sixel，每 6 行一带，216 色立方体和 16 级中性灰，无抖动 |

常规 PNG 使用 8 位 RGB 通道。省流量模式保持栅格尺寸，PNG 改用索引色，PNG 与 Sixel 共用 216 色立方体和 4 档中性灰。照片、浅色线条及渐变可能损失细节。字符模式禁用画质切换。

## 4. 布局与渲染

1. 进入备用屏，隐藏光标，启用 SGR 鼠标。底部预留一行状态栏，正文宽度扣除侧栏。窗口不足两行时暂停正文绘制。
2. `LEAFPDF_CELL=宽x高` 可指定每格像素，宽 4–96、高 6–192。图形模式可查询终端字符格尺寸，首次短暂等待后使用系统报告或 10×20，迟到的有效回复可触发重绘。Sixel 的 `w` 可锁定 10×20。
3. 正文不超过 80 列、窗口不超过 24 行、或正文高度不超过 700 像素时自动适宽，其余情况整页适配。手选模式跨窗口调整保留，按 `=` 恢复自动策略。
4. 有效视口最多 8192×4320 像素。适宽基准为视口宽除以页宽，整页基准取宽高比例中的较小值。倍率依次为 1、1.4、2、2.8、4、5.6、8、11.2、16、22.4、32、44.8、64。保持纵横比，窄页水平居中、顶部对齐。
5. 偏移按溢出区域的 0–10000 表示。单步最多移动溢出的 15%，并受半屏步长及最小单位约束。鼠标拖动依据按下点计算绝对位移。指针缩放尽量保持锚点下的页面内容不动，边缘处钳制。
6. 只渲染视口。使用同步更新序列包围画面与状态栏。同网格下 Kitty 覆盖同一图片，Sixel 和 iTerm2 清除旧画面露出的边缘。窗口或侧栏几何布局变化后重建画面。

## 5. 交互与状态

| 场景 | 输入 | 预期结果 |
| --- | --- | --- |
| 正文 | j、空格、PageDown / k、PageUp | 下页 / 上页，限制在文档范围内 |
| 正文 | gg、Home / G、End / 数字后接 G | 首页 / 末页 / 指定页，页码从 1 起 |
| 正文 | `[` / `]` | 后退 / 前进，恢复页码、缩放、偏移和适配策略 |
| 正文 | + / - / f / = | 放大 / 缩小 / 切换适宽与整页 / 重置 |
| 正文 | 方向键、H J K L、h l | 平移。无纵向溢出时上下方向键翻页 |
| 正文 | 左键拖动、滚轮、Ctrl+滚轮、z | 拖动、滚动至边缘后翻页、指针缩放、切换普通滚轮用途 |
| 显示 | b / w | 图形画质切换 / Sixel 网格切换 |
| 搜索 | /、Enter、退格、Esc、n、N | 输入、提交、删除、取消、下一匹配页、上一匹配页 |
| 侧栏 | t、o、Tab、Esc | 切换缩略图、大纲、焦点、关闭 |
| 侧栏聚焦 | j/k、上下键、滚轮、左右键、Enter | 移动选择、切换视图或跳转。点击条目直接跳转 |
| 会话 | ?、q、Ctrl+C、Ctrl+D | 查看提示或退出。搜索输入期间可打印字符归搜索框处理 |

**历史**在进程内保留最近 128 次页面访问，包含当前页。页内缩放、滚动更新当前记录。搜索、书签、直接跳页和翻页均可回退。后退后另行翻页会丢弃前进分支。恢复时使用当前窗口、侧栏和画质，边界按键不越界。

**搜索**首次提交非空查询时提取全文并转换为小写，后续复用。按换页符分隔，查询去除首尾空白并转小写，按子串匹配。每页仅返回一次，先定位当前页及之后的第一项，必要时绕回。输入最多 256 字节。Linux 提取失败显示提示并继续阅读。扫描件需要已有文本层。

**侧栏**在窗口至少 30 列、6 行时可见。缩略图宽度为窗口的四分之一，限制在 14–23 列。大纲宽度为三分之一，限制在 15–40 列。最多显示 64 项，仅渲染可见缩略图。同屏移动选择只更新标记。大纲按需读取，保留层级，标题过滤控制字符。无书签时列出页码。没有内部目标的条目不可跳转。跳转后正文获得焦点。

## 6. 实现边界与资源

| 模块 | 职责 |
| --- | --- |
| [main.rs](src/main.rs)、[windows_console.rs](src/windows_console.rs) | 参数、终端生命周期、事件分派、阅读状态、状态栏 |
| [source.rs](src/source.rs)、[layout.rs](src/layout.rs) | 文件获取、生命周期、页面到视口的几何变换 |
| [pdf.rs](src/pdf.rs) | Linux x86_64 与 WSL，Poppler GLib、Cairo、pdftotext |
| [macos.rs](src/macos.rs)、[apple.m](src/apple.m) | Apple Silicon，PDFKit、Core Graphics、系统 zlib |
| [windows_pdf.rs](src/windows_pdf.rs) | Windows x64，PDFium，随包提供 PDFium 与 libdeflate DLL |
| [graphics.rs](src/graphics.rs)、[png.rs](src/png.rs)、[sixel.rs](src/sixel.rs) | 协议选择、像素转换、压缩、分片和终端输出 |
| [cache.rs](src/cache.rs)、[sidebar.rs](src/sidebar.rs)、[search.rs](src/search.rs) | 最近视图、预取、侧栏与全文检索 |

- 最近视图按使用顺序保留至多 6 帧，编码缓冲区分配容量合计不超过 64 MiB。单帧超限仍显示。该预算不含预取、原始像素、文本、终端和原生库内存。
- 缓存按页、网格、侧栏占宽、适配模式、倍率、偏移和画质区分。整页 1× 时忽略不影响画面的偏移。命中后复用编码结果和步长，仍需向终端传输。
- 单个后台线程独立打开文档。1× 时沿阅读方向预取相邻页，新计划替换待处理请求。前台只等待正在渲染的相同视图。退出时唤醒并回收线程。
- 合并已排队的相同翻页键、缩放指令和同位置同向滚轮事件，不为合并额外等待。非整页 1× 时跨页先取得新布局，再处理剩余输入。拖动只使用连续移动中的最新位置，保留释放事件。
- 单次编码可复用相邻相同扫描行，压缩器直接写入 PNG 的 IDAT 空间。改变编码实现后必须验证解码像素、CRC、分块结束标记和透明的输入处理。
- 文件打开失败、无页面、非法尺寸或前台渲染失败返回错误。正常退出时清理 Kitty 图片、关闭鼠标、恢复光标和主屏及原控制台模式。强制终止无法保证清理。

## 7. 验收与发布

| 验收项 | 可复现检查 |
| --- | --- |
| 单元逻辑与原生接口 | `cargo test`，macOS、Windows 结合 LEAFPDF_FIXTURE 测试原生后端 |
| 画面、搜索、尺寸、管道和退出 | [smoke.py](tests/smoke.py) |
| Rex 识别、画质、PNG 解码、批量输入与跨页 | [protocols.py](tests/protocols.py)，整页连续翻两页只发一张正文图，跨页余量与逐步输入一致 |
| 书签、缩略图、历史、键盘 | [sidebar.py](tests/sidebar.py)、[navigation.py](tests/navigation.py) |
| SSH 一次传输、路径引用、端口及异常 | [remote.py](tests/remote.py)，使用替身客户端 |
| Windows 安装包 | [windows.py](tests/windows.py)，在 ConPTY 中打开、翻页、切换侧栏并退出 |
| 性能 | [benchmark.py](tests/benchmark.py)，同主机、相同构建参数和文档，对比中位数、P95 及输出字节 |

```sh
cargo build --release
python3 packaging/verify.py target/release/leafpdf
python3 tests/benchmark.py --protocol kitty --wheel --runs 20 ./before ./after
python3 tests/benchmark.py --protocol kitty --drag --runs 20 ./before ./after
```

基准默认使用 220×64 伪终端、12×20 字符格和合成 PDF。滚轮基准在第二页放大一级后一次发送 8 格，计至第三页输出完成。真实 Rex 解码、GPU 绘制、SSH 加密及网络抖动须单独测量。实机验收应覆盖扫描件、混合横竖页、连续滚动反向、缩放拖动、侧栏打开时调整窗口及退出后终端恢复。

[发布流程](.github/workflows/release.yml) 对目标为 master 的拉取请求、master 推送及手动运行执行验证。仅 master 推送在三端通过后发布。Linux 交付单文件和 tar.gz，macOS 交付 arm64 可执行文件，Windows 交付 x64 ZIP。每份产物配套 SHA-256 文件。发布前校验版本和摘要，串行发布，旧提交不能替换最新版本。同一提交重复执行跳过已发布标签，版本已被其他提交使用时追加构建号。出现回归时保留已有发布记录，可先使用上一版产物，修复后重新走三端验证。
