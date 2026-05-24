# FSRS 集成方案：从"记忆算法"到"元认知引擎"

> **状态**: 规划稿 — 基于 2026-05-16 全面代码审查
> **审查范围**: 全部 1500+ 行 Rust 源代码 + 14 份文档 + skills + AGENTS.md
> **当前完整度**: ~35%
> **目标完整度（S0-S1）**: ~65%

---

## 〇、FSRS 的本质：一个统一的数学内核

FSRS 在 agent4 中拥有双重身份，二者不是矛盾而是迁移：

| 身份 | 数学 | agent4 中的角色 |
|------|------|----------------|
| **Free Spaced Repetition Scheduler** | DSR 模型 + `w: [f32; 19]` 参数 | 缓存答案的"记忆力"衰减模型 |
| **Fact-Sensitive Retrieval System** | 同上的预测机制 | 零推理预判引擎（Oracle + Preheater + Evictor） |

核心公式（`fsrs/state.rs`）：
```rust
R = 0.9 ^ (elapsed_days / stability_days)    // 缓存可回忆性
```

原本预测**人脑遗忘曲线**的模型，被跨域迁移到预测**缓存答案失效时间**——同一个公式，不同的应用域。

---

## 一、代码审查关键发现

### 🔴 阻断级：FSRS 有骨架无神经

| FSRS 组件 | 实现状态 | 是否接入执行管线 |
|-----------|---------|----------------|
| `FsrsState` (DSR 模型) | ✅ 完整（`state.rs` 103行） | 部分（`get_or_create`/`update_rating`） |
| `FsrsOracle::predict()` | ✅ 完整（150+ 行决策逻辑） | ❌ **无处调用** |
| KNN 难度估计 | ✅ 完整（5近邻+加权平均） | ❌ 从未被调用 |
| 方向先验 EMA | ✅ 完整（`direction_prior` 表） | ❌ 无上游消费 |
| 场景可缓存率 | ✅ 完整（10个场景预设） | ❌ 无上游消费 |
| 预热器 Preheater | ❌ 未实现 | — |
| 淘汰器 Evictor | ⚠️ 只有 TTL 过期 | — |

### 🔴 其他关键缺陷

1. **`FlowEngine::execute_flow()`** — 直接返回 `Err("pending refactor")`，整个 `/api/flows/:id/execute` 不可用
2. **`list_executions()`** — DashMap 迭代器已验证正确（DashMap 6 的 `RefMulti` 自动解引用），可从缺陷列表移除
3. **`AutoThink`**（450行完整代码）— 从未被实例化
4. **`IntentNormalizer`**（420行完整代码）— 从未被实例化
5. **`TimeBudget`**（339行+测试）— 从未被集成到执行流程
6. **`cosine_similarity`** — 定义在 `intent_normalizer.rs` 中被 `fsrs/oracle.rs` 用三级 `super::` 引用，耦合脆弱
7. **`ModelInfo` 构造** — 6 处重复映射代码
8. **AGENTS.md 文件路径错误** — 写的是 `src/error/error.rs`，实际是 `src/error.rs`

---

## 二、接入架构：四层漏斗的代码落地

```
请求 POST /api/flows/:id/execute {input: "...", deep: false}
  │
  ▼
┌─ Stage-0: 零推理判定层 ──────────────────────────────┐
│  ① NgramCache::get(input)        ← 精确哈希匹配       │
│     ├─ 命中 + R > 0.95 → ReturnCached (<1ms)         │
│     └─ 未命中 ↓                                      │
│                                                       │
│  ② model_registry::embed() → query_emb               │
│                                                       │
│  ③ IntentNormalizer::lookup(emb) ← 语义等价匹配      │
│     ├─ 命中 + R_cluster > 0.85 → ReturnCached (<10ms) │
│     └─ 未命中 ↓                                      │
│                                                       │
│  ④ AutoThink::classify(query) → scenario             │
│                                                       │
│  ⑤ C1 语义缓存 (见 doc/04) — cos > 0.92→命中【待实现】    │
│     └─ 未命中 ↓                                       │
│                                                       │
│  ⑥ C1.5 工具缓存 (见 doc/04) — 确定性工具结果缓存【待实现】  │
│     └─ 未命中 ↓                                       │
│                                                       │
│  ⑦ FsrsOracle::predict(                              │
│       query_emb, c0, c1, scenario, cold_start         │
│     ) → PredictedAction                               │
│     ├─ ReturnCached            → 返回                 │
│     ├─ FastGenerate(200t)      → Stage-2 FAST         │
│     ├─ MultiDirection(2-3)     → Stage-2 多方向        │
│     └─ DeepPath(4方向)         → Stage-2 DEEP          │
│                                                       │
│  ⑧ 最终方向数 = min(FSRS推荐, TimeBudget硬限)          │
│     TimeBudget::new(FAST|DEEP).direction_cap()        │
└───────────────────────────────────────────────────────┘
  │
  ▼
┌─ Stage-1: 预热层 (异步, 不阻塞 Stage-2) ───────────────┐
│  · KV Prefix 预热 (共享前缀 prefill)                    │
│  · FSRS EMA top-2 方向 prompt 预加载                      │
│  · 搜索 Tier-1 预取 (并行 3 源)                           │
│  → 此层异步执行，与 Stage-2 重叠，不增加延迟                │
│  → 见 doc/00-core-architecture.md §一 Layer 1           │
├─────────────────────────────────────────────────────────┤
│                                                         │
│  ⚠️ Stage-1 当前代码未实现（仅 doc/05-time-budget 中有    │
│     预热层的时间预算分配），将在 S1-P2 阶段实现。           │
│                                                         │
└─────────────────────────────────────────────────────────┘
  │
  ▼ (与 Stage-1 重叠，Stage-1 非阻塞)
┌─ Stage-2: 生成层 ────────────────────────────────────┐
│  FlowEngine::execute_dag_nodes()                      │
│    ├─ 拓扑排序 → 并行层                                │
│    ├─ TimeBudget 实时监控，超时截断                     │
│    └─ LlmCall / Embed / Router 节点分发                │
└───────────────────────────────────────────────────────┘
  │
  ▼
┌─ Stage-3: 后处理 ────────────────────────────────────┐
│  ① NgramCache::set(query, output)    ← C0 同步写回   │
│  ② tokio::spawn { IntentNormalizer::insert } ← C0.5  │
│  ③ tokio::spawn { FsrsOracle::record_knn_entry }     │
│  ④ FsrsOracle::record_decision(hit/miss)             │
└───────────────────────────────────────────────────────┘
  │
  ▼
  返回 FlowResult JSON
```

---


## 三、具体修改清单（每批 3 步，A* 关键路径优先）

> **分组规则**：每 3 步为一批。第一批（★）是 A* 关键路径——做完即打通 `/api/flows/:id/execute` 全链路。
> 每批完成后执行 `cargo check && cargo test` 并做 L0 review（lcrop §R）。

### ★ A* 关键路径：打通 execute_flow（~220 行，35% → 55%）

| 步骤 | 文件 | 改动 | 行数 |
|:--:|------|------|:--:|
| **1** | `src/flow/engine.rs` | **重写 `execute_flow()`** — Stage-0 五步判定（ngram → embed → IntentNormalizer → AutoThink → FsrsOracle::predict → PredictedAction）+ Stage-2 DAG 拓扑执行 + Stage-3 异步写回 | +200 |
| **2** | `src/config.rs` + `src/flow/engine.rs` | `AppState` + `FlowEngine` 新增 `intent_normalizer: Arc<IntentNormalizer>` + `auto_think: Arc<AutoThink>` 字段及构造参数 | +15 |
| **3** | `src/main.rs` | 创建 `IntentNormalizer` + `AutoThink` 实例，注入 `FlowEngine` + `AppState` | +10 |

**里程碑**: `POST /api/flows/:id/execute` 完整可用，Stage-0 判定链路打通。

### 第二批：节点执行 + 清理（~60 行，55% → 60%）

| 步骤 | 文件 | 改动 | 行数 |
|:--:|------|------|:--:|
| **4** | `src/flow/engine.rs` | 实现 `execute_single_node()` 按 NodeType 分发（LlmCall→chat, Embed→embed, …） | +40 |
| **5** | `src/flow/engine.rs` | 修复 `list_executions()` DashMap 迭代器 | +3 |
| **6** | `src/utils.rs` | 将 `cosine_similarity` 从 `cache/intent_normalizer.rs` 迁移至此（消除三级 `super::` 引用） | +15 |

### 第三批：代码清理 + 重复消除（~20 行，60% → 63%）

| 步骤 | 文件 | 改动 | 行数 |
|:--:|------|------|:--:|
| **7** | `src/models/registry.rs` | 实现 `From<ModelDef> for ModelInfo`（消除 6 处重复构造） | +8 |
| **8** | `src/api/handlers.rs` | 全部 6 处 `ModelInfo` 构造替换为 `.into()` | -12 |
| **9** | `AGENTS.md` | 修正路径：`error/error.rs`→`error.rs`，`config/config.rs`→`config.rs` | ±2 |

### 第四批：TimeBudget + 配置（~80 行，63% → 68%）

| 步骤 | 文件 | 改动 | 行数 |
|:--:|------|------|:--:|
| **10** | `src/flow/engine.rs` | 集成 `TimeBudget`：创建 → Phase 前 `can_execute()` → `should_abort()` 截断 | +30 |
| **11** | `config/app.json` | 创建默认配置文件 | +20 |
| **12** | `src/main.rs` | 添加 CLI 参数：`--config` / `--port` / `--deep` | +25 |

### 第五批：FSRS 缓存聚类淘汰（~75 行，68% → 72% — 见 `doc/12`）

| 步骤 | 文件 | 改动 | 行数 |
|:--:|------|------|:--:|
| **13** | `src/cache/intent_normalizer.rs` | `evict_oldest()` 升级为遗忘曲线淘汰（最低 `R = 0.9^(elapsed/S)`） | +20 |
| **14** | `src/cache/intent_normalizer.rs` | 新增 `review_cluster()` — 命中时触发 FSRS update(S, D) | +25 |
| **15** | `src/fsrs/oracle.rs` | `predict()` 集成聚类级 S/D/R 判断（替代简单 near_miss 布尔） | +30 |

### 第六批：Task 系统（见 `doc/11`）

| 步骤 | 改动 | 参考 |
|:--:|------|------|
| **16** | 数据结构 Task/TaskList/Blocker | `src/task/types.rs` |
| **17** | 依赖解析 + 状态传播 + 持久化 | `src/task/engine.rs` |
| **18** | FSRS + TimeBudget 集成 | `predict_difficulty()` + `compute_deadline()` |

### 第七批：多 Agent + 流式（见 `doc/11`）

| 步骤 | 改动 |
|:--:|------|
| **19** | task_* 工具替换 todo_* |
| **20** | Task→Subagent 自动分配 + Judge 验证 |
| **21** | `api/ws.rs` + `api/openai.rs` 替换 stub（SSE + /v1/chat/completions） |

### 远期：S3-S4 高级特性

| 步骤 | 改动 |
|:--:|------|
| 22 | FsrsOracle 预热器 Preheater：转移概率 + KV 预取 |
| 23 | MCTS rollout 升级为 FSRS 感知的符号推理 |
| 24 | 三层记忆系统 M1/M2/M3 |
| 25 | Session fork/merge 分支管理 |
| 26 | A* 调度器 + Slot 管理器 |
| 27 | AutoThink 规则可微化（DSR-LM 风格） |

---

## 四、完成后的执行验证示例

```
用户 POST /api/flows/:id/execute {"input": "解释 Rust 所有权"}

Stage-0:
  ├─ NgramCache: hash("解释 Rust 所有权") = 0x7f3a...
  ├─ miss → model_registry.embed("local-embed", "解释 Rust 所有权")
  ├─ IntentNormalizer: cosine(emb, cluster[3]) = 0.91 > 0.88
  │  → R_cluster = 0.93 > 0.85 → 命中!
  │  → 直接返回缓存答案 (总耗时 <10ms) ✅

Stage-0 (未命中场景):
  ├─ miss → AutoThink::classify("解释 Rust 所有权")
  │  → Scenario::CodeGen + difficulty_delta=0.0
  ├─ FsrsOracle::predict(...):
  │   ├─ C0 miss, C1 miss, C1 near_miss=false
  │   ├─ KNN: 5 neighbors → weighted D = 3.5
  │   ├─ scenario=code_gen, cacheability=0.05
  │   → MultiDirection { num_directions: 2, max_tokens: 200 }
  ├─ TimeBudget: FAST mode → direction_cap = 3
  ├─ final: min(2, 3) = 2 方向

Stage-2:
  ├─ topological_layers() → [input] → [llm_call×2] → [merge] → [output]
  ├─ 方向0: direct_answer (temp=0.5, 200t)
  ├─ 方向1: step_by_step (temp=0.3, 200t)
  ├─ merge → 合成输出

Stage-3 (异步):
  ├─ NgramCache::set("解释 Rust 所有权", "...")
  ├─ IntentNormalizer::insert(emb, "...", d=3.5)
  └─ FsrsOracle::record_knn_entry(emb, d=3.5)

返回: { execution_id, node_results, final_output, metadata }
```

---

## 五、完整度提升追踪

```
                   当前         A*关键路径后   第二批后    第三批后    第四批后    第五批后
                   ──────      ───────────   ────────   ────────   ────────   ────────
flow/engine          30%           90%          90%        90%        90%        90%
cache/normalizer    100%(未接入)   100%(已接入)  100%       100%       100%       100%(FSRS淘汰)
models/auto_think   100%(未接入)   100%(已接入)  100%       100%       100%       100%
fsrs/oracle          60%(未用)     90%(已接入)   90%        90%        90%        95%(聚类S/D)
time_budget         100%(未集成)    0%            0%         0%       100%(已集成) 100%
cache/ngram         100%          100%          100%       100%       100%       100%
fsrs/state           80%           80%           80%        80%        80%        80%
models/registry     100%          100%          100%       100%       100%       100%
mcts/tree            60%           60%           60%        60%        60%        60%
embed/registry       10%           10%           10%        10%        10%        10%
api/ws                0%            0%            0%         0%         0%         0%
api/openai            0%            0%            0%         0%         0%         0%
config/app.json       0%            0%            0%         0%       100%       100%

整体                 ~35%          ~55%          ~60%       ~63%       ~68%       ~72%
```

> **A* 关键路径后（前 3 步）**：execute_flow 就绪，IntentNormalizer + AutoThink + Oracle 全部接入管线。
> **第四批后**：TimeBudget 硬时钟生效。**第五批后**：FSRS 遗忘曲线淘汰替代简单 TTL。

---

## 六、附录：相关文档索引

| 文档 | 内容 |
|------|------|
| `doc/00-core-architecture.md` | 四层漏斗 + FSRS Oracle 设计 |
| `doc/01-fsrs-oracle.md` | FSRS 预言机详细设计 |
| `doc/04-cache-optimization.md` | C0/C0.5/C1/C1.5/C2/C3a 六层缓存 |
| `doc/05-time-budget.md` | TimeBudget 硬时钟分配 |
| `doc/09-roadmap.md` | S0-S4 路线图 |
| `doc/10-fsrs-integration-plan.md` | ← 本文档 |
| `doc/12-fsrs-cache-clustering.md` | 🆕 FSRS 缓存聚类：遗忘曲线驱动的分布对齐 |
| `doc/ERRATA-GUIDANCE.md` | 🔴 文档勘误（必读） |
| `doc/appendices/known-defects.md` | 8 个已知缺陷 |
| `AGENTS.md` | 开发方法论 + lcrop 质量循环 |
