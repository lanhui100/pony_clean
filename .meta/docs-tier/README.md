# docs-tier/ —— 文档分层契约（按 tier 分类法给每个事实安一个家）

## 已激活文档家清单

> **「原理」引用的出处**：本文的 methodology 引用指向 ponygo 框架仓库的
> `docs/methodology.md`：<https://github.com/lanhui100/ponygo/blob/main/docs/methodology.md>。
> 原理层唯一真相源在框架仓库，实例不复制——复制即漂移。

每一 tier 的「该承载什么 / 不该承载什么」均固定分工：**AGENTS.md**（agent 自动加载的治理规则）与 **README**（人读契约）不混用。

| tier | Job（该承载） | 不承载 | 本项目家 |
|---|---|---|---|
| 常载命约 | 每次会话必载的 standing orders，1-3 行每条，链到 home | 故事/示例/复述 | `AGENTS.md` / `CLAUDE.md` ✓ |
| 文档标准 | tier 分类 / 写作规则 / slop checklist | 具体文档正文 | `docs/AGENTS.md` ✓ |
| 架构地图 | 组合、核心模块、接缝、扩展点（有序地图） | 类型细节/决策理由/状态标注 | `docs/ARCHITECTURE.md` |
| 决策记录 | 活动决策（当前态现在时） | 迁移计划/验收清单 | `.agents/notes/` ✓（历史选型见 `docs/DESIGN.md`） |
| 事故复盘 | 事故年表、证据、因果链、预防 | 教学叙事 | `docs/postmortem/`（按需创建） |
| how-to | 带编号验证步的操作指引 | 设计理由（→ 决策记录） | `docs/RELEASE_BUILD.md` / `RELEASE_CHECKLIST.md` |
| 用户文档 | 产品面向指南 | 贡献流程/决策史 | `README.md` / `README.en.md` |
| 包/模块契约 | 单模块配置/语义/限制/扩展点 | 逐行注释复述 | `crates/pony_core/README.md` |
| 工程过程记录 | 已完成的 spec、task、review 等交付证据 | 当前契约/活动决策/产品事实 | `02_REVIEWS/`、`03_TASKS/`、`04_SPECS/`、`99_LOGS/` |

**放置速查**：bug → 事故复盘；理由 → 决策记录；过程 → how-to；契约 → 包 README；standing orders → 常载命约 + 理由链；交付过程证据 → 工程过程记录。

## slop checklist（审计清单）

- 同一条规则出现在多个家（留一个家，其余链过去）；
- 叙述历史/战争故事（previously/now/no longer——状态会腐烂）；
- 实现状态标注（"implemented!"/"future:"——布局与 manifest 携带状态，散文不携带）；
- 手抄目录/逐行注释复述（源码或生成器是权威）；
- 段落墙、强调通胀（到处都是 bold = 没有强调）。
