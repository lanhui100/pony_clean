# Agent Note: 更新源改为 MinIO 首选 + GitHub 兜底（先镜像再公开）

Status: implemented

## Problem

`src-tauri/tauri.conf.json` 的 `plugins.updater.endpoints` 此前只有 GitHub Releases 一条清单地址
（`https://github.com/lanhui100/pony_clean/releases/latest/download/latest.json`）。无代理网络下
检查更新频繁超时——实测单个约 1KB 的 `latest.json` 常需 20 秒以上才能取到，用户侧表现为更新检查
失败、安装包下载慢。同生态的 pony-speak / pony-agent 已运行「公网 MinIO 首选 + GitHub Releases
兜底」的分发链路（此前 ADR-013 因 CNB 备用清单长期滞后而收敛为 GitHub 单平台，见
`docs/DESIGN.md#adr-013-发版与更新源收敛为-github-单平台移除-cnb`）。

## Decision

1. **更新端点**（`src-tauri/tauri.conf.json`）：`plugins.updater.endpoints` 按优先级配置为
   `https://s3.ponyjob.top/pony-clean/latest.json` 在前，GitHub Release 固定地址兜底。端点编译进
   二进制，因此自该版本起才启用新顺序（旧客户端仍走 GitHub，需完成一次普通升级过渡）。
2. **发布流水线**（`.github/workflows/build-installers.yml`）：正式 tag 发版按「创建/复用草稿
   Release 并上传资产 → 校验草稿资产与清单 → 镜像到 MinIO 公网桶并回验 → 公开草稿为 latest →
   公开后校验」执行，任一步失败都不公开 Release（fail-closed）。正式 tag 发版在构建前即校验
   `MINIO_S3_ACCESS_KEY` / `MINIO_S3_SECRET_KEY` 齐全。
3. **镜像对象与桶**：MinIO 桶 `pony-clean`（公网前缀 `https://s3.ponyjob.top/pony-clean/`）仅开放
   匿名 `s3:GetObject`，禁止列桶；CI 写入使用桶级最小权限账号 `pony-clean-ci`（策略
   `pony-clean-ci-rw`，只覆盖该桶）。上传顺序为不可变安装包与 `.sig` 先传（
   `public, max-age=31536000, immutable`）、`latest.json` 最后传（
   `public, max-age=0, must-revalidate`），写入后经公网 URL 回验版本、前缀与安装包 HTTP 200。
4. **清单双版本**：GitHub Release 附件的 `latest.json` 保留 GitHub 下载地址作兜底；MinIO 上的
   `latest.json` 由流水线把平台 URL 改写为 MinIO 前缀后再上传。

## Alternatives considered

- **只镜像安装包、清单仍从 GitHub 取（B 方案）**：改动最小、不涉及发布顺序，但检查更新那一步仍走
  GitHub（实测 20 秒以上），只解决下载慢的一半问题，否决。
- **继续只保留 GitHub 并指引用户配置代理**：普通用户不可用，无法消除检查更新的超时，否决。
- **完全移除 GitHub 兜底只保留 MinIO**：自建对象存储或公网入口维护时所有客户端断更；保留 GitHub
  作为第二顺序兜底几乎无额外维护成本，否决。

## Consequences

- 无代理网络下检查更新与下载安装包都优先命中 `https://s3.ponyjob.top/pony-clean/`。
- 每次正式发版要求 MinIO 凭据就绪且公网回验通过，MinIO 故障将阻断发版（fail-closed，防止只发半边），
  并增加数秒到数十秒的镜像上传耗时。
- Tauri updater 按端点顺序命中第一个可解析清单即停止：镜像滞后会被误判「已是最新」，因此流水线
  强制先镜像再公开（GitHub 兜底只在 MinIO 超时或报错时生效）。