# agent4 — Speed-First 架构 + 跨项目集成指南

> **速度是默认，质量是选项。**
> 最长路径需要 `--deep` 参数才能打开。
> FSRS + 缓存是第一加速器，推理是最后手段。
> **先看其他 agent 的实现再动手。**

---

## 核心指标

| 指标 | 目标 |
|------|------|
| 缓存命中率 | **>50%** (零推理) |
| 平均延迟 | **~1.3s** |
| P95 延迟 | **<3s** |
| P99 延迟 | **<15s** |

## 文档地图

```
doc/
├── README.md                  ← 入口：Speed-First 总览 + 跨项目集成
├── 00-core-architecture.md    ← 四层漏斗 + FSRS Oracle + FAST/DEEP
├── 01-fsrs-oracle.md          ← FSRS 预言机：零推理预判
├── 02-fast-path.md            ← 默认 FAST 路径 (≤3s, 85% 请求)
├── 03-deep-path.md            ← --deep 路径 (≤30s, 完整 5 阶段)
├── 04-cache-optimization.md   ← 六层缓存级联 + 意图归一化
├── 05-time-budget.md          ← TimeBudget 硬时钟控制器
├── 06-auto-think.md           ← AutoThink 规则引擎 (5因子分类)
├── 07-gpu-cpu-pipeline.md     ← 双引擎流水线重叠 + KV Cache Slot API
├── 08-three-layer-memory.md   ← 三层记忆 (M1/M2/M3)
├── 09-roadmap.md              ← 实现路线图 S0-S4
├── 10-fsrs-integration-plan.md ← 🆕 FSRS 代码审查 + 接入方案
├── 11-task-system-design.md    ← 🆕 Todo→Task 范式升级 (DAG + 执行轨迹 + 外部上下文 + 分层验证)
├── 12-fsrs-cache-clustering.md ← 🆕 FSRS 缓存聚类：遗忘曲线驱动的分布对齐
├── 13-mcp-tool-integration.md  ← 🆕 MCP 工具集成：Phase 1b+ 能力网格
├── 14-scheduler-slot.md        ← 🆕 A* 调度器 + Slot 管理器
├── ERRATA-GUIDANCE.md         ← 🔴 文档勘误与修正指南（必读）
│
├── appendices/
│   ├── old-arch-reference.md  ← 原质量优先架构 (docs-origin)
│   └── known-defects.md       ← 已知缺陷与缓解措施
│
└── python/                    ← Python MVP 实现 (C 核心 + Python 封装)
    ├── README.md              ← 使用说明
    ├── FEATURES.md            ← 已实现功能清单
    ├── Makefile               ← 构建脚本
    ├── agent3_minimal.c       ← C 核心实现
    └── TEST-REPORT.md         ← 测试报告
```

## 三条铁律

1. **缓存 > 推理** — 50%+ 请求应在零推理下返回，FSRS 预言机负责判断何时缓存可靠
2. **FAST 是默认，DEEP 是选项** — 用户不传 `--deep` 就不走完整路径
3. **时间预算是硬约束** — 超时截断，返回已有最佳结果，不阻塞用户

---

## 跨项目实现参考

agent4 的设计和实现借鉴了项目群中其他 4 个 agent 的经验。每次实现新功能前，**先查阅对应的外部参考**。

| 功能 | 外部参考（文件路径） | 借鉴内容 |
|------|--------------------|---------|
| 多方向并行 + 交叉讨论 | `ai/agent2/docs/architecture.md` Phase 1b→1c | 方向并行 → 交换摘要 → 交叉审阅 → 融合 |
| 多智能体辩论 | `ai/MiroThinker/README.md` | MiroThinker multi-agent debate framework |
| MCP 工具集成 | `ai/agent2/crates/search/` | MCP client (SSE / Streamable HTTP) |
| A* 调度器 + Slot 管理 | `ai/agent2/crates/routing/` | 最小化延迟的模型 slot 分配 |
| 工作流步骤 + 模板变量 | `ai/agent/USAGE.md` | `{query}` / `{step:id}` 模板、visible 控制 |
| 标签路由 | `ai/agent/USAGE.md` | tags 匹配模型分配、步骤依赖 |
| Session 即 Git 分支 | `ai/agent2/docs/architecture.md` | fork 探索 → merge 沉淀 |
| 三层记忆体系 | `doc/08-three-layer-memory.md` | 工作记忆 → 缓存RAG → 归档 |
| lcrop 开发方法论 | `ai/agent2/AGENTS.md` §1-§R | 渐进式 Rust 质量循环 |
| TimeBudget 硬时钟 | `doc/05-time-budget.md` | FAST 3s / DEEP 30s 硬截止 |
| GPU/CPU 流水线重叠 | `doc/07-gpu-cpu-pipeline.md` | 投机解码、KV Prefix 预热 |
| 意图归一化缓存 | `doc/04-cache-optimization.md` | L0.5 语义等价查询共享缓存 |
| FSRS 预言机 | `doc/01-fsrs-oracle.md` | 零推理预判 + KNN 难度估计 |

### 外部库评估

详见项目根 `README.md`（`ai/agent4/README.md`）「外部库可行性评估」章节：

- **llmguidance** → ❌ 不存在 Rust 实现。使用 system_prompt + schemars 替代。
- **langchain-rust** → ❌ 架构不匹配。agent4 的 DAG 流引擎更灵活。参考其 Chain invoke 模式即可。
