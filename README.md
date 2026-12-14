# LeafPDF

[项目规格与验收标准](SPEC.md) · [发布版本](https://github.com/CokeAsh/leafpdf/releases)

用 Rust 写的终端 PDF 阅读器，适用于 Windows、macOS、Linux 和 WSL，支持通过 SSH 打开远程文件。支持 Sixel、Kitty 或 iTerm2 图片协议的本地终端可以显示原版式，包括扫描页和图表。纯文本终端可用 `--symbols` 预览，画质会下降。

## macOS

仅支持 Apple Silicon（arm64）。下载 [macOS 可执行文件](https://github.com/CokeAsh/leafpdf/releases/latest/download/leafpdf-macos)。使用系统 PDFKit、Core Graphics 和 zlib，无需 Homebrew 或其他 PDF 工具。

```sh
curl -fL https://github.com/CokeAsh/leafpdf/releases/latest/download/leafpdf-macos -o leafpdf
chmod +x leafpdf
./leafpdf report.pdf
```

在 iTerm2、WezTerm、Kitty、Ghostty 或 Rex 中查看图形页面。系统自带的 Terminal.app 默认显示灰度字符预览。支持 `t` 缩略图、`o` 大纲、`/` 搜索、鼠标拖动和 SSH 阅读。下载文件采用本地临时签名，没有 Apple 开发者签名或公证。可从 [Releases](https://github.com/CokeAsh/leafpdf/releases/latest) 获取 SHA-256 校验文件。

从源码编译需要 Rust 和 Xcode Command Line Tools。在项目目录执行 `cargo build --release`，Cargo 会自动编译 Objective-C 接口。

## Windows x64

下载 [Windows 压缩包](https://github.com/CokeAsh/leafpdf/releases/latest/download/leafpdf-windows-x86_64.zip)，解压后保留同目录下的两个 DLL。在支持 Sixel 的 Windows Terminal 中执行以下 PowerShell 命令。

```powershell
.\leafpdf.exe .\report.pdf
.\leafpdf.exe -P 223 user@host:~/report.pdf
```

远程阅读需要系统提供 `ssh.exe`。终端无法显示图片时加 `--symbols`。Windows 版使用 PDFium 渲染和搜索，支持缩略图与书签。源码构建需要 x64 MSVC Rust 工具链、Python 3 和 PowerShell 7，运行 `./packaging/windows.ps1` 会下载并校验依赖、执行测试和打包。

## Linux x86_64 便携版

```sh
curl -fL https://github.com/CokeAsh/leafpdf/releases/latest/download/leafpdf-linux-x86_64 -o leafpdf
chmod +x leafpdf
./leafpdf report.pdf
```

Arch Linux、WSL 等环境可直接复制 `target/release/leafpdf-linux-x86_64`，无需安装 Poppler、Cairo、字体包、Chafa 和搜索工具。请在 Linux 文件系统中运行。

```sh
scp -P 223 user@host:~/Code/leafpdf/target/release/leafpdf-linux-x86_64 ./leafpdf
chmod +x ./leafpdf
./leafpdf --version
./leafpdf -P 223 user@host:~/Documents/report.pdf
```

单文件版需要 Linux x86_64、可执行的用户缓存目录、`/proc`、`/bin/sh`、常用 coreutils 工具、tar 和 gzip。首次启动校验并解包到 `${XDG_CACHE_HOME:-$HOME/.cache}/leafpdf` 下的独立版本目录，约占 100 MiB。远程读取沿用当前系统的 OpenSSH、主机配置和认证。缓存目录禁止执行时，可将 `XDG_CACHE_HOME` 设到可执行的位置，也可解压 `leafpdf-linux-x86_64.tar.gz` 并运行其中的 `leafpdf`。

构建便携版时，在本项目的 Ubuntu x86_64 构建环境先生成 release 二进制，再执行 `python3 packaging/build.py`。打包脚本依赖系统库、字体、poppler-data、Chafa、pdftotext 和 dpkg 数据库。它仅在打包副本中将 Poppler 的数据路径重定向至包内 CMap 目录。包内 `licenses/` 记录运行库的版本和版权说明。

## Linux 源码构建与运行

使用 Rust 2021，无第三方 Rust crate。构建时静态链接 libdeflate，在 Ubuntu 或 Debian 上编译前安装 `sudo apt install libdeflate-dev`。运行时需要 `libpoppler-glib.so.8`（需提供 `poppler_document_new_from_fd`）、`libcairo.so.2` 和 `libgobject-2.0.so.0`。系统的 libtiff 等库仍可能间接依赖 `libdeflate.so.0`。搜索需要 `poppler-utils`，字符画模式优先使用 `chafa`，缺失时自动使用内置灰度预览。

通过 scp 复制程序后，在运行它的 Ubuntu 或 Debian 机器上安装依赖并检查是否还有缺失项。

```sh
sudo apt install libpoppler-glib8 libcairo2 libdeflate0 poppler-utils chafa
ldd ./leafpdf | grep 'not found'
./leafpdf --version
```

### 编译

```sh
cargo build --release
./target/release/leafpdf report.pdf
```

或者 `rustc --edition=2021 -O src/main.rs -o leafpdf`。如果 PDF 文件在 Ubuntu 上，在 SSH 会话内运行，Windows 端用支持 Sixel 的 Windows Terminal，建议先不经过 tmux。

## SSH 阅读

两种方式都只需要一个文件参数。假设已将服务器的 SSH 别名设为 `work`。

| 在哪里运行 | 命令 | 传输内容 |
|---|---|---|
| 登录服务器后 | `leafpdf report.pdf` | 按需传输渲染后的页面，自动启用省流量模式 |
| 本地 Windows、macOS、Linux 或 WSL | `leafpdf work:report.pdf` | 启动时下载一次 PDF，后续交互全部在本地完成 |

没有别名时使用 `leafpdf user@host:/path/report.pdf`。自定义 SSH 端口时可用 `leafpdf -P 223 user@host:~/Documents/report.pdf`。相对路径从远端登录目录开始，带空格时给整个参数加引号，如 `leafpdf "work:Documents/课程 说明.pdf"`。已有的同名本地文件优先。直接读取远端 PDF 使用本机的 OpenSSH 客户端和现有 SSH 配置，服务器只需要能执行 `cat`，无需安装 LeafPDF。使用前请确认允许将文件传到本机。

### 服务器上阅读

在服务器上运行时，检测到 `SSH_TTY`、`SSH_CONNECTION` 或 `SSH_CLIENT` 就自动启用省流量模式。状态栏显示 `SSH`。检测不到时可以手动指定，按 `b` 可随时切换。

```sh
./target/release/leafpdf --ssh report.pdf
./target/release/leafpdf --ssh --rex report.pdf
./target/release/leafpdf --full-quality report.pdf
```

省流量模式保持渲染尺寸，把中性灰缩减为四档，Kitty 和 iTerm2 使用索引色 PNG。正文页通常节省较多流量，照片、渐变和浅色细线可能丢失细节。连续按下相同的翻页键时，已排队的按键合并到目标页显示。按 `b` 或启动时加 `--full-quality` 可恢复常规编码。

### 本地阅读远端文件

`leafpdf work:report.pdf` 也支持以下等效的管道用法，便于自定义 SSH 参数。

```sh
ssh -T user@host 'cat -- /path/to/report.pdf' | ./target/release/leafpdf -
```

此方式先传完整文件，再在本地显示。翻页、搜索和拖动不再依赖 SSH。临时文件在退出时释放。Linux 使用 `/proc/self/fd`，macOS 使用 `/dev/fd`，Windows 使用关闭时自动删除的文件。需要控制终端和足够的本地临时空间。文件很大或只读一两页时，直接在服务器上运行可能更快。

## 终端图形协议

| 客户端或环境 | 自动选择 | 手动选择 |
|---|---|---|
| Rex、Kitty、Ghostty | Kitty Graphics | `--kitty` 或 `--rex` |
| iTerm2、WezTerm | iTerm2 内联图片 | `--iterm2` |
| Mac 自带 Terminal.app | 灰度字符预览 | `--symbols` |
| Windows Terminal 和未识别环境 | Sixel | `--sixel` |
| 纯文本终端 | 手动启用 | `--symbols` |

选择顺序为命令行参数、环境变量 `LEAFPDF_PROTOCOL`、终端环境标识。可选值为 `auto`、`kitty`、`iterm2`、`sixel` 和 `symbols`。SSH 不一定传递客户端的终端标识。通过 SSH 在 Rex 中阅读时可直接运行 `./target/release/leafpdf --protocol kitty report.pdf`。请在直接连接下测试，多路复用器可能拦截图形序列。

Kitty 和 iTerm2 路径通过终端直接传输 PNG，无需共享文件。Kitty 使用同一个图片 ID 更新画面。iTerm2 在图片较大时使用 3.5 版引入的分段传输。

## 缩略图与大纲

按 `t` 打开左侧缩略图，按 `o` 查看 PDF 书签大纲。选中条目后按 Enter 跳转到目标页顶部，焦点自动回到正文。星号标记当前页。支持多级书签和命名目标，无书签时显示可跳转的页码列表。仅跳转到文件内的页面，不打开外部链接。

| 操作 | 快捷键或鼠标 |
| --- | --- |
| 移动选择 | ↑ / ↓、j / k 或在侧栏内滚动 |
| 跳转 | Enter 或点击缩略图、页码、书签 |
| 切换视图 | 侧栏聚焦时按 ← / → 或点击侧栏标题 |
| 切换正文和侧栏焦点 | Tab |
| 关闭 | Esc、点击右上角 x 或再次按当前视图的快捷键 |

侧栏默认关闭。窗口小于 30 列或 6 行时自动隐藏，放大后恢复。缩略图只绘制可见项，同一屏内移动选择时不重传图片。

## 操作

| 键位 | 操作 |
| --- | --- |
| j、空格、PageDown / k、PageUp | 下一页 / 上一页 |
| Home / End | 首页 / 末页 |
| `[` / `]` | 后退 / 前进，恢复历史页的缩放、适配方式和阅读位置 |
| b | 切换省流量和常规画质 |
| f | 切换适宽和整页显示 |
| gg / G / 2G | 首页 / 末页 / 第 2 页 |
| + / - / = | 放大 / 缩小 / 恢复自动适配（13 档，1–64 倍） |
| 按住鼠标左键拖动 | 平移页面，仅在超出阅读区的方向生效 |
| Ctrl + 滚轮 | 以鼠标所在字符格为中心缩放 |
| 滚轮 | 上下滚动，到页边界后翻页 |
| z | 切换普通滚轮的滚动和缩放功能 |
| w | 切换 Windows Terminal 的 10×20 Sixel 网格和原有尺寸设置 |
| 方向键或 H J K L | 平移可见区域，无垂直溢出时上下方向键翻页 |
| /、n / N | 按页搜索正文、跳转到下一/上一匹配页 |
| ? / q | 键位提醒 / 退出 |

搜索依据 PDF 文本层，不做 OCR，也不会在图片上高亮。最多保留 128 次页面访问记录。最近视图缓存最多 6 帧，编码缓冲区合计不超过 64 MiB；首次翻到未缓存页仍需渲染。

窗口不超过 80 列、行数不超过 24 行或阅读区高度不超过 700 像素时，默认按宽度显示，保留底部一行状态栏。用 ↑ / ↓ 滚动查看超出屏幕的内容。较大的窗口默认显示整页。两种模式都保留页面比例，因此窄而高的窗口可能在下方留白。按 `f` 手动选择后，调整窗口会保留所选模式，按 `=` 恢复自动适配。

鼠标需要终端转发 SGR 鼠标事件。如果 Ctrl + 滚轮改变了终端字号，按 `z` 后直接滚动即可缩放 PDF，再按一次恢复滚动。

图形模式优先使用终端回复的字符格尺寸，再使用系统报告的像素尺寸。若 Windows Terminal 中图片只占左上角，按 `w` 固定为 10×20，再按 `f` 可切换适宽和整页。若终端不回报，可以用 `LEAFPDF_CELL=10x20 leafpdf report.pdf` 手动指定字符格宽高（像素）。

## 性能

Rex 等终端中，已排队的同向同位置滚轮事件和相同翻页键会合并显示，常规画质和省流量模式都生效。缩放或适宽阅读时，跨页后会按新页尺寸继续处理剩余滚动。PNG 编码复用相同扫描行，并直接写入压缩数据。

Sixel 在相同终端尺寸下原位覆盖画面，缩小时只清理旧图露出的边缘。大图分带并行编码，快速重复的同向缩放指令会合并。

Linux 的 Sixel 模式在进程内复用 Poppler 文档，由 Cairo 按终端像素尺寸渲染可见区域。Rust 直接把像素按每 6 行一组编码为 Sixel，采用 216 色立方体和 16 级灰度，无抖动。照片和渐变可能出现色带。整页模式会后台预渲染阅读方向上的相邻页，缩放和平移按需渲染。

终端未及时返回字符格尺寸时，先使用系统尺寸或默认的 10×20 像素显示，收到回复后自动校正。高延迟 SSH 下可预设 `LEAFPDF_CELL` 避免重复绘制。

## 测试

```sh
cargo test
python3 tests/smoke.py
python3 tests/protocols.py
python3 tests/remote.py
python3 tests/sidebar.py
python3 tests/navigation.py
python3 tests/benchmark.py --protocol kitty --wheel target/release/leafpdf
python3 tests/benchmark.py --protocol kitty --drag target/release/leafpdf
python3 tests/benchmark.py --mbps 10 --rtt 40 --pdf report.pdf target/release/leafpdf
python3 tests/benchmark.py target/release/leafpdf
python3 tests/benchmark.py --pdf report.pdf --runs 20 target/release/leafpdf
```

基准使用 220×64 字符的本地伪终端，每格 12×20 像素，分别统计启动到首屏、立即翻到第二页、放大一级的耗时中位数、P95 和图像传输字节数。计时截止到完整画面输出，不含 SSH 网络和客户端绘制。默认使用合成文档，可指定至少两页的 PDF，或传入多个可执行文件进行对比。加 `--pause 0.5` 可测阅读停顿半秒后翻页的表现。

`--wheel` 使用合成 PDF，在放大后的第二页连续滚动 8 格，统计至第三页输出完成的耗时和字节数。请单独运行，不能与 `--drag` 或 `--pdf` 合用。

使用 `--protocol sixel|kitty|iterm2` 指定基准测试的输出协议。`--drag` 在每轮缩放后测量 15 次拖动，并统计整屏清除次数。

`--mbps 10 --rtt 40` 模拟 10 Mbit/s 带宽和 40 ms 往返延迟并设置 SSH 会话标识。此时统计包括模拟传输时间，不包含实际 SSH 加密、压缩、网络抖动或终端绘制。

## 自动发布

合入或推送到 `master` 时，GitHub Actions 分别构建 Linux x86_64、macOS arm64 和 Windows x64。三端测试和文件校验全部通过后，自动发布到 [GitHub Releases](https://github.com/CokeAsh/leafpdf/releases)。版本号取自 Cargo.toml，版本已存在时追加 `-build.运行编号`。拉取请求和手动构建只执行验证。
