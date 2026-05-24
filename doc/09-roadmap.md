# 实现路线图（速度优先排序）

> **每一阶段产出可运行、可验证的东西。**
> 
> **A* 关键路径**：第一批 3 个步骤（★）打通 `/api/flows/:id/execute` 全链路——
> 重写 execute_flow → 注入 IntentNormalizer + AutoThink → 创建实例。
> 详见 `doc/10-fsrs-integration-plan.md` §三。

---

## Phase S0: 零推理判定层（1 周· ★ A* 关键路径）

| 任务 | 文件 | 验证 | 状态 |
|------|------|------|:--:|
| C0 Hash 缓存 (DashMap) | `cache/ngram.rs` | 命中率 > 15% | ✅ |
| AutoThink 规则引擎 | `models/auto_think.rs` | 分类准确率 > 80% | ⚠️ 未接入 |
| FSRS Oracle 预判逻辑 | `fsrs/oracle.rs` | 零推理判定准确率 > 90% | ⚠️ predict() 未调用 |
| TimeBudget 控制器 | `time_budget.rs` | 超时截断时间 < 0.1ms | ⚠️ 未集成 |
| 意图归一化缓存 (C0.5) | `cache/intent_normalizer.rs` | 额外提升 10% 命中率 | ⚠️ 未接入 |

**里程碑**: 50% 请求在 <10ms 内返回<br>
**当前阻滞**: `FlowEngine::execute_flow()` 直接返回 stub 错误，需重写

## Phase S1: 快速生成层 (2 周)

| 任务 | 文件 | 验证 |
|------|------|------|
| Phase 1a + 微自评 | `scenario/phase_1a.rs` | 单次回答 < 1.5s |
| Phase 1b-FAST (2方向) | `scenario/phase_1b.rs` | Early Term 正确 |
| KV Prefix 预热 (2 slot) | `models/kv_prefix.rs` | 减少 64% prefill 时间 |
| 搜索 Tier-1 预取 | `search/tier1.rs` | 预取时间 < 300ms |
| SSE 流式输出 | `gateway/stream.rs` | 首字节 < 100ms |
| Python MVP 封装 | `python/` | 兼容现有 eval 脚本 |

**里程碑**: 80% 请求在 <500ms 内返回

## Phase S1.5a: FSRS 缓存聚类淘汰（新增，0.5 周 — 见 `doc/12`）

> **核心**: 将 FSRS 遗忘曲线作为缓存淘汰判定器，淘汰「最低未来复用概率」的聚类

| 任务 | 文件 | 验证 |
|------|------|------|
| 聚类淘汰升级为遗忘曲线 | `cache/intent_normalizer.rs` | `evict_oldest()` → 最低 R=0.9^(elapsed/S) |
| 命中触发 FSRS update | `cache/intent_normalizer.rs` | `review_cluster()` 更新 S/D |
| Oracle 集成聚类级 S/D | `fsrs/oracle.rs` | `predict()` 使用聚类 R 替代布尔 near_miss |

**里程碑**: 缓存淘汰质量从「淘汰最旧」→「淘汰最不可能复用」

## Phase S1.5b: Task 系统 — Todo→DAG 任务管理（新增，1 周）

> **参考**: Claude Tasks 范式迁移 (`doc/11-task-system-design.md`)
> **核心**: 从线性 Todo 升级为带依赖关系的 DAG 任务系统，支撑跨 Session / 多 Agent 项目执行

| 任务 | 文件 | 验证 |
|------|------|------|
| 数据结构 (Task/TaskList/Blocker) | `src/task/types.rs` | 序列化/反序列化正确 |
| 依赖解析+状态传播 | `src/task/engine.rs` | `ready_tasks()` 返回正确顺序 |
| 跨 Session 持久化 | `src/task/engine.rs` | 写文件→读文件状态一致 |
| DAG 拓扑+状态门控 | 复用 `flow/types.rs::topological_layers()` | 依赖链自动推进 |
| FSRS 难度预测集成 | `predict_difficulty()` | KNN 预估误差 < 1.0 D |
| TimeBudget 截止管理 | `compute_deadline()` | 超时截断正确 |
| task_* 工具替换 todo_* | 运行时工具集 | 向后兼容所有已用 todo 的场景 |

**里程碑**: Agent 能管理含依赖关系的多任务项目，跨 Session 不丢失状态

## Phase S1.5c: 多 Agent 编排（新增，1 周，接 S1.5b）

| 任务 | 文件 | 验证 |
|------|------|------|
| Task→Subagent 自动分配 | `task/orchestrator.rs` | 多 Subagent 并行正确 |
| Judge 验证回环 | `task/judge.rs` | 每个 Task 完成后自动 Judge |
| Ready→Active→Completed 自动流转 | `task/engine.rs` | 依赖链完整传播 |
| 环境变量绑定 `AGENT4_TASK_LIST_ID` | `main.rs` | 多 Session 共享状态 |
| REST API `/api/task/*` | `api/handlers.rs` | CRUD + dispatch + plan |

**里程碑**: Main Agent 自动分解项目 → 分配 Subagent → Judge 验证 → 汇总

## Phase S2: 缓存极限 (1 周)

| 任务 | 文件 | 验证 |
|------|------|------|
| C1 语义缓存 + FSRS R 判定 | `cache/semantic.rs` | 命中率 +15% |
| 缓存主动刷新 (FSRS 驱动) | `cache/refresh.rs` | 过期率 < 5% |
| 冷热分层存储 | `cache/tiered.rs` | 内存占用 < 512MB |
| FSRS 自适应过期阈值 | `core/fsrs_adaptive.rs` | 场景自适应正确 |
| 难度 KNN 预估 | `core/knn_difficulty.rs` | 预估误差 < 1.0 D |

**里程碑**: 缓存总命中率 > 50%

## Phase S3: DEEP 路径 (2 周)

| 任务 | 文件 | 验证 |
|------|------|------|
| Phase 1b-DEEP (4方向) | `scenario/phase_1b_deep.rs` | 4 方向 < 8s |
| Phase 1c (分支对战) | `scenario/phase_1c.rs` | 对战收敛 < 4s |
| Phase 2 (云端教练) | `scenario/phase_2.rs` | 教练输出可缓存 |
| Phase 3-5 (收敛+求解+合成) | `scenario/phases_3_5.rs` | 全流程 < 30s |
| 投机解码 | `models/speculative.rs` | 节省 40% 推理时间 |

**里程碑**: DEEP 全流程 < 30s, 用户可见质量提升

## Phase S4: 预热 + 自演化 (1 周)

| 任务 | 文件 | 验证 |
|------|------|------|
| FSRS 预热器 | `cache/preheater.rs` | 预热后延迟 -30% |
| 方向权重 EMA 先验 | `core/ema_prior.rs` | 冷启动 → 预热 < 20 请求 |
| 提示词 P⁺/P⁰/P⁻ 移动 | `core/prompt_lifecycle.rs` | 移动不丢失 |
| 三层记忆持久化 | `cache/memory_store.rs` | 崩溃恢复 |
| 离线蒸馏路由器 | `routing/distiller.rs` | 路由准确率 > 90% |

**里程碑**: 连续使用后平均延迟下降 30%+

---

## 速度验证基准

```
benchmark: 1000 条 MMLU-Pro / GPQA 混合请求

指标             目标          当前 (Python MVP)
────────────────────────────────────────────────
C0 命中率         15%          0%     ← 没实现
C0.5 命中率       10%          0%     ← 没实现
C1 命中率         15%          0%     ← 没实现
缓存总命中率      >50%          0%
FAST P50          <100ms        N/A
FAST P95          <3s           N/A
DEEP P99          <15s          N/A
Python 兼容       ✅            ✅
```

## 依赖关系

```
S0: 依赖 cache + models 模块 ← 先做 (零推理判定层)
  ↓
S1: 依赖 S0                    ← 其次 (快速生成)
  ├──→ S1.5a: 依赖 S0         ← 并行 (FSRS缓存聚类淘汰, doc/12)
  ├──→ S1.5b: 依赖 S0         ← 并行 (Task 系统, doc/11)
  └──→ S1.5c: 依赖 S1.5b      ← 多 Agent 编排
  │
  ├──→ S2: 依赖 S0             ← 并行 (缓存极限优化)
  │
  └──→ S3: 依赖 S1+S2          ← DEEP 路径
        ↓
       S4: 依赖 S3              ← 预热+自演化
```
