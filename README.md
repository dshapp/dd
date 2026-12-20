# ResHub

一体化资源平台：**检索 → 下载 → AI 整理 → 多协议访问 / 在线播放**，单个 Rust 二进制（内嵌 Web 管理后台），
支持 macOS / Windows / Linux，amd64 / arm64 / armv7，可在 512MB 内存的 ARM 设备上运行（空闲约 35MB 内存，不含 aria2）。

| 能力 | 实现（复用的开源组件） |
|---|---|
| 资源搜索 | Torznab 协议对接 **Jackett / Prowlarr**（覆盖数百站点）+ 22 个内置来源（综合 / 影视 / 动漫，见下文）；并发聚合、按 info-hash 去重、超时与熔断 |
| 下载 | **aria2**（托管子进程，JSON-RPC）：HTTP/HTTPS/FTP/SFTP/磁力/种子/Metalink，多连接分片、断点续传、多源镜像、限速、DHT/PEX/LPD；迅雷 thunder:// 等链接自动解码；进程或引擎崩溃后自动续传 |
| 整理 | 自研 guessit 风格名称解析（中英文/剧集/动漫）+ 规则分类，置信度低时调用 **OpenAI 兼容 LLM**（DeepSeek / OpenAI / 本地 Ollama）；目录 `分类/标题 (年份)/`、`剧集/标题/Season 01/`；移动 / 硬链接（可继续做种）/ 复制；崩溃安全 |
| 访问 | HTTP 直链（Range）、**WebDAV**（dav-server）、**FTP**（libunftp）、**SMB**（Linux 托管 Samba smbd；macOS / Windows 使用系统共享）、**RSS** 输出与订阅自动下载 |
| 播放 | 浏览器直接播放；不支持的编码（MKV/HEVC/AC3/DTS…）由 **ffmpeg** 按需 HLS 转码（H.264 只转封装，支持 VideoToolbox/NVENC/QSV/VAAPI 硬件编码，可任意拖动）；SRT/VTT 字幕；视频/图片/音频缩略图 |
| 管理后台 | React + Ant Design：顶部导航 + 全站搜索（本地文件与网络资源聚合）、下载（默认首页，实时速度/连接数/BT 文件选择）、媒体库、文件管理（上传/重命名/移动/删除/改分类）、图片浏览、RSS、设置与状态（仅管理员）、用户（管理员 / 只读） |

## 快速开始

```bash
# 依赖：aria2（必需，发行包已附带 Linux/Windows 静态版）；ffmpeg（可选：缩略图与转码）
brew install aria2 ffmpeg            # macOS
sudo apt install aria2 ffmpeg        # Debian/Ubuntu

./reshub                             # 当前目录生成 reshub.toml、data/、library/、downloads/
# 打开 http://<ip>:8080 ，初始管理员密码打印在日志中，也保存在 data/initial_admin_password.txt
./reshub passwd admin <新密码>        # 重置密码
./reshub service                     # 输出 systemd / launchd / Windows 服务配置
```

### 下载

在 GitHub Releases 页面下载对应平台的包（附 `SHA256SUMS.txt`）：

| 文件 | 说明 |
|---|---|
| `reshub-<版本>-<平台>-full.tar.gz / .zip` | **单文件版**：aria2 + ffmpeg 已内嵌（Linux amd64 / arm64 / armv7、Windows x64） |
| `reshub-<版本>-<平台>.tar.gz / .zip` | 精简版：reshub + 附带的 aria2c，ffmpeg 需自行安装（另有 macOS、Windows ARM） |

发版：推送 `v*` 标签（如 `git tag v0.1.0 && git push origin v0.1.0`），GitHub Actions 自动构建全部平台并发布 Release 与 ghcr.io 镜像。

**单文件版（无需 Docker，适合 NAS / ARM 小板子）**：发行包中 `*-full` 版本已把 aria2c、ffmpeg、ffprobe 内嵌进 `reshub`，
下载后 `chmod +x reshub && ./reshub` 即可。首次启动时解压到 `data/bin/`（只解压一次，升级后自动更新；
不会增加常驻内存）。查找顺序：配置中的路径 → 内嵌 → 程序同目录 / `bin/` → PATH；设置 `RESHUB_NO_BUNDLED=1` 可禁用内嵌版本。
自行构建：

```bash
scripts/fetch-bundle.sh aarch64-unknown-linux-musl          # 生成 bundle/<target>/*.zst
cargo zigbuild --release --features bundled --target aarch64-unknown-linux-musl
# 可用自己裁剪编译的 ffmpeg 减小体积：FFMPEG_BIN=... FFPROBE_BIN=... scripts/fetch-bundle.sh <target>
```

内嵌的 aria2 与 ffmpeg 为 GPL 软件，以未修改的独立程序形式分发，许可证见发行包 `licenses/`。

Docker（含 aria2 + ffmpeg + samba，多架构）：`docker compose -f docker/docker-compose.yml up -d`

### 常用环境变量
`RESHUB_CONFIG` `RESHUB_LISTEN` `RESHUB_DATA_DIR` `RESHUB_LIBRARY_ROOT` `RESHUB_INCOMING` `RESHUB_PROFILE=lowmem`
`RESHUB_ARIA2_PATH` `RESHUB_FFMPEG_PATH` `RESHUB_PROXY` `RESHUB_AI_BASE_URL` `RESHUB_AI_API_KEY` `RESHUB_AI_MODEL` `RESHUB_TMDB_API_KEY`

完整配置见 [config/reshub.example.toml](config/reshub.example.toml)，绝大多数选项也可在网页「设置」中修改。

### 搜索来源
内置来源开箱即用（可能受网络环境限制，可在设置里配置代理或镜像 `search.base_urls`，每个来源自带多个镜像自动切换）：

| 类型 | 来源 |
|---|---|
| 综合 | Knaben（元搜索，聚合数十站点）、The Pirate Bay (apibay)、Torrents-CSV、BitSearch、BT4G、LimeTorrents、TorrentDownloads、KickassTorrents、TorrentKitty、Rutor、Internet Archive、1337x（默认关闭） |
| 电影 | YTS |
| 动漫 / ACG | Nyaa、动漫花园、蜜柑计划、萌番组、ACG.RIP、爱恋动漫、漫猫动漫、SubsPlease |
| 成人（默认关闭） | Sukebei |

推荐自建 [Jackett](https://github.com/Jackett/Jackett) 或 [Prowlarr](https://github.com/Prowlarr/Prowlarr)，把 Torznab 地址与 API Key 填到「设置 → 搜索」。

### 访问方式
| 协议 | 地址 | 认证 |
|---|---|---|
| Web | `http://host:8080` | 账号密码 |
| HTTP 直链 | `http://host:8080/files/<路径>?token=…` | 令牌（网页"复制直链"生成） |
| WebDAV | `http://host:8080/dav/` | Basic（ResHub 账号；只读用户只读） |
| FTP | `ftp://host:2121`（设置中开启） | ResHub 账号 |
| SMB | `smb://host/ResHub`（设置中开启） | 访客只读 / 系统账号 |
| RSS | `http://host:8080/rss/library.xml?token=…&category=movie` | 长期只读令牌（RSS 页面获取） |

## 低配设备
`profile = "lowmem"`：2 个工作线程、最多 2 个并发下载、aria2 磁盘缓存 4MB、关闭实时转码与目录监听。
直接播放和其余功能不受影响。建议下载目录与媒体库位于同一磁盘，整理为瞬时 rename。

## 开发
```bash
cd web && pnpm install && pnpm dev        # 前端开发服务器（代理到 127.0.0.1:8080）
cargo run                                 # 后端
cd web && pnpm build && cd .. && cargo build --release   # 前端会被嵌入二进制
cargo test                                # 单元测试 + 集成测试（需要 aria2c）
node e2e/run.mjs [--online] [--keep]      # 全链路自测：驱动 release 二进制 + 本地 HTTP/FTP/BT/Torznab/AI/RSS 夹具
```

代码结构：
```
src/
  download/   aria2 托管、RPC、任务状态机与对账、链接解析
  search/     Torznab、内置来源、聚合去重熔断
  organize/   名称解析、规则 + AI 分类、移动/撤销
  library/    索引、目录监听、ffprobe、缩略图、HLS 转码
  share/      WebDAV、FTP、RSS、SMB
  server.rs   REST API / WebSocket 推送 / 文件服务
web/          React 管理后台
```

## 法律声明
ResHub 只检索公开索引的元数据并调用下载工具，请仅下载你有权获取的内容，遵守所在地法律。
