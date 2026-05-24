# agent4 — Dify-like Visual Model Connector

**Speed-first architecture with FSRS self-growth, MCTS visualization, ngram cache, and parallel execution.**

agent4 is a visual (drag-and-drop) flow engine that connects LLM models, embeddings, caches, routers, and MCTS decision trees into executable DAG pipelines. It is the Rust-native successor of the agent3 speed-first architecture, with additional cross-project implementation patterns integrated from `agent/`, `agent2/`, `agent3/`, and `MiroThinker/`.

---

## Quick Start

```bash
# Build and run
cargo run --release

# Open browser at http://localhost:8080
# Create a flow visually, then:
curl -X POST http://localhost:8080/api/flows/:id/execute \
  -H "Content-Type: application/json" \
  -d '{"input": "你的问题"}'
```

---

## Architecture Overview

```
          ┌─────────────────────────────┐
          │  REST API (axum)            │
          │  /api/flows/*               │
          │  /api/execute/*             │
          └──────────┬──────────────────┘
                     │
          ┌──────────▼──────────────────┐
          │  Flow Engine (DAG)          │
          │  · Topological execution     │
          │  · Parallel layers           │
          │  · Per-node FSRS tracking    │
          └──────────┬──────────────────┘
                     │
  ┌──────────────────┼──────────────────────┐
  │                  │                       │
  ▼                  ▼                       ▼
┌────────┐   ┌──────────────┐   ┌────────────────┐
│ Cache  │   │ Model        │   │ MCTS Tree      │
│ · ngram│   │ Registry     │   │ · expand       │
│ · C0   │   │ · chat       │   │ · backprop     │
│ · C1   │   │ · embed      │   │ · visualize    │
│ · FSRS │   │ · rerank     │   └────────────────┘
└────────┘   └──────────────┘
```

---

## Node Types

| Node Type       | Description                              | Implementation Path            |
|-----------------|------------------------------------------|--------------------------------|
| `Input`         | Receives user message                    | `src/flow/engine.rs` → auto    |
| `Output`        | Sends to HTTP response                   | `src/flow/engine.rs` → auto    |
| `LlmCall`       | Calls a model (chat completion)          | `src/flow/engine.rs` + `src/models/registry.rs` |
| `Embedding`     | Computes text embedding                  | `src/models/registry.rs`       |
| `Rerank`        | Reranks documents                        | `src/models/registry.rs`       |
| `Cache`         | Ngram cache lookup                       | `src/cache/ngram.rs`           |
| `Router`        | Condition-based routing                  | `src/flow/engine.rs`           |
| `Parallel`      | Fan-out marker                           | `src/flow/engine.rs`           |
| `Merge`         | Combine parent outputs                   | `src/flow/engine.rs`           |
| `Transformer`   | Template-based data transform            | `src/flow/engine.rs`           |
| `MctsNode`      | MCTS tree expansion point                | `src/mcts/tree.rs`             |
| `FsrsGrow`      | FSRS self-growing node                   | `src/fsrs/state.rs`            |

---

## Current Implementation (src/)

| Module      | Files                                                        | Status     | Lines |
|-------------|--------------------------------------------------------------|------------|-------|
| `flow/`     | `engine.rs`, `types.rs`, `mod.rs`                            | ✅ Working  | ~690  |
| `cache/`    | `ngram.rs`, `intent_normalizer.rs`, `mod.rs`                 | ✅ Working  | ~760  |
| `fsrs/`     | `oracle.rs`, `state.rs`, `knn.rs`, `mod.rs`                  | ✅ Working  | ~770  |
| `mcts/`     | `tree.rs`, `mod.rs`                                          | ✅ Basic    | ~528  |
| `models/`   | `registry.rs`, `auto_think.rs`, `mod.rs`                     | ✅ Working  | ~740  |
| `pipeline/` | `stage_router.rs`, `mod.rs`                                   | ✅ Working  | ~190  |
| `api/`      | `handlers.rs`, `openai.rs`, `ws.rs`, `mod.rs`                | ✅ Working  | ~710  |
| `task/`     | `engine.rs`, `types.rs`, `mod.rs`                             | ✅ Basic    | ~258  |
| `config/`   | `config.rs` (in src/)                                        | ✅ Working  | ~144  |
| `time_budget` | `time_budget.rs` (in src/)                                 | ✅ Working  | ~339  |
| `embed/`    | `registry.rs`, `mod.rs`                                      | ✅ Working  | ~15   |
| `error`     | `error.rs` (in src/)                                         | ✅ Working  | ~37   |
| `utils`     | `utils.rs` (in src/)                                         | ✅ Working  | ~13   |

---

## 外部库可行性评估

### llmguidance

**搜索结论：不存在已知的 Rust 库。**

- crates.io / GitHub 上未找到名为 `llmguidance` 的 Rust 包。
- 相关的 Python 生态：**guidance** (https://github.com/guidance-ai/guidance) 和 **outlines** (https://github.com/outlines-dev/outlines) 提供结构化生成（JSON Schema / regex 约束），但均为 Python 实现。
- **Rust 替代方案**：agent4 的 `LlmCall` 节点可以通过 `system_prompt` 约束输出格式（JSON mode），或在模型 registry 层对输出做后处理解析。更严格的结构化约束可考虑：
  - 本地推理引擎（如 `llama.cpp` 的 `grammar` 参数）支持 GBNF grammar 约束
  - `schemars` + `serde_json` 做输出验证（已在 Cargo.toml 中依赖 `schemars`）

**建议：不引入 llmguidance。使用已有的 system_prompt + schemars 验证即可满足需求。**

### langchain-rust

**存在，但评估为不适合 agent4 当前架构。**

crates.io 上有 3 个相关 crate：

| Crate | 作者 | 下载量 | 版本 | 活跃度 |
|-------|------|--------|------|--------|
| `langchain-rust` | Abraxas-365 | **137,801** | v4.6.0 | ✅ 活跃 |
| `langchain-ai-rust` | fanjia1024 | 89 | v5.0.1 | 🟡 新 |
| `langchain` | kvnvelasco | 6,575 | v0.2.2 | ❌ 停滞 |

**为什么不引入 langchain-rust：**

1. **架构不匹配** — agent4 的核心是 DAG 可视化流引擎（Dify-like），而 langchain-rust 是链式调用 API（Python LangChain 的移植）。agent4 的 `FlowEngine` 已经实现了比 langchain-rust 更灵活的执行模型（拓扑排序 + 并行层 + FSRS 自生长）。

2. **过度抽象** — langchain-rust 的 Chain / Agent / Tool 抽象层会增加不必要的间接调用。agent4 已经通过 `NodeType` 枚举直接实现了 13 种节点类型。

3. **控制权** — agent4 需要完全控制缓存、FSRS、MCTS 的执行流程。引入 langchain-rust 会引入外部执行器，破坏现有的四层漏斗 / TimeBudget 控制。

4. **依赖体积** — langchain-rust 依赖链较深，会增加编译时间。

**建议：不引入 langchain-rust。可从其设计中学到：**
- Chain 的 `invoke()` 模式可参考用于标准化节点执行接口
- Tool abstraction 可参考用于未来的 MCP 工具集成（见下节）

---

## 跨项目实现参考（集成指南）

以下是从 `agent/`、`agent2/`、`agent3/`、`MiroThinker/` 中提取的可直接用于 agent4 的实现模式和路径。

### 1. 多方向并行 + 交叉讨论（来自 agent2 + MiroThinker）

**来源**：`ai/agent2/crates/scenario/` (Phase 1b → 1c), `ai/MiroThinker/` (multi-agent debate)

**原理**：多个 LLM 方向并行推理 → 交换摘要 → 交叉审阅修正 → 融合输出。

**agent4 实现路径**：在 `FlowEngine` 中新增 `DebateNode` 节点类型：

```rust
// src/flow/engine.rs — 新增 DebateNode 处理
NodeType::Debate => {
    let directions = vec![
        ("direct_answer", 0.5),   // temperature
        ("step_by_step", 0.3),
        ("critical_check", 0.4),
        ("diverse_perspective", 0.8),
    ];
    // 1. 并行生成所有方向
    let results = join_all(directions.iter().map(|(dir, temp)| {
        let msg = format!("[{}] {}", dir, node_input);
        model_registry.chat_completion(model_id, &messages, *temp, max_tok)
    })).await;

    // 2. 方向间交换摘要（每方向 ≤30 tokens）
    let summaries: Vec<String> = results.iter()
        .map(|r| r.as_ref().map(|t| &t[..t.len().min(200)]).unwrap_or(""))
        .collect();

    // 3. 交叉审阅：各方向基于他人视角修正
    // 4. 融合输出
    Ok(merged_output)
}
```

**参考文件**：
- `ai/agent2/docs/architecture.md` → Phase 1b "多方向并行分析", Phase 1c "交叉讨论"
- `ai/MiroThinker/README.md` → "interactive scaling" / "multi-agent debate"

---

### 2. MCP 工具集成（来自 agent2）

**来源**：`ai/agent2/crates/search/` (MCP tool search + orchestration)

**原理**：agent2 通过 MCP 协议（Model Context Protocol）集成外部工具，支持 SSE / Streamable HTTP 两种传输方式。

**agent4 实现路径**：新增 `search/` 模块 + `McpTool` 节点类型：

```
src/
├── search/                     # 新建
│   ├── mod.rs                  # MCP client 注册
│   ├── mcp_client.rs           # SSE/HTTP MCP 客户端
│   └── tool_registry.rs        # 工具注册 + 缓存 (L1.5)
├── flow/
│   ├── types.rs                # 新增 NodeType::McpTool
│   └── engine.rs               # MCP 工具调用逻辑
```

**关键协议**（来自 agent2 `search/` crate）：
```rust
// MCP 工具调用协议
struct McpTool {
    name: String,
    description: String,
    input_schema: serde_json::Value,
    server_url: String,           // MCP server endpoint
    transport: McpTransport,      // SSE | StreamableHttp
}

async fn call_mcp_tool(tool: &McpTool, args: &str) -> Result<String> {
    // SSE 传输: POST /messages?session_id=xxx
    // Streamable HTTP: POST /tool/call
}
```

**参考文件**：
- `ai/agent2/crates/search/` → MCP client 实现
- `ai/agent2/docs/architecture.md` → Phase 1b "方向-工具语义匹配"

---

### 3. A* 调度器 + Slot 管理器（来自 agent2）

**来源**：`ai/agent2/crates/routing/`

**原理**：agent2 使用 A* 搜索 + slot 管理器来调度多模型并发请求，最小化延迟。

**agent4 实现路径**：新增 `routing/` 模块：

```
src/
├── routing/                     # 新建
│   ├── mod.rs
│   ├── scheduler.rs             # A* 调度器
│   └── slot_manager.rs          # 模型 slot 分配
```

**调度逻辑**（参考 agent2 实现）：
```rust
struct SlotManager {
    model_slots: HashMap<String, Vec<Slot>>,  // model_id → slots
}

impl SlotManager {
    /// A* 搜索最优 slot 分配 (最小化累积延迟)
    fn assign(&mut self, model_id: &str, estimated_tokens: u32) -> Option<SlotId> {
        // 1. 找到最早空闲的 slot
        // 2. 预估完成时间 = prefill_tps * prompt_tokens + gen_tps * gen_tokens
        // 3. 返回最优 slot
    }
}
```

**参考文件**：
- `ai/agent2/crates/routing/` → 调度器源码
- `ai/agent2/AGENTS.md` → 项目结构: `crates/routing/`

---

### 4. Workflow 步骤系统 + 模板变量（来自 agent / neg.schedule）

**来源**：`ai/agent/USAGE.md` (neg.schedule workflow steps)

**原理**：neg.schedule 的工作流支持多步骤依赖、标签路由、模板变量 `{query}` / `{step:id}`、隐藏中间步骤。

**agent4 实现路径**：增强现有 `Flow` 结构，添加步骤级可见性和模板引擎：

```rust
// src/flow/types.rs — 新增字段
pub struct FlowNode {
    // ... 现有字段
    pub visible: bool,              // 步骤输出是否在最终响应中可见 (参考 neg.schedule)
    pub deps: Vec<String>,          // 依赖步骤 (与 edges 互补)
    pub in_tok_estimate: u32,       // 预估输入 token 数
    pub out_tok_estimate: u32,      // 预估输出 token 数
}

// 新增 TemplateEngine
impl FlowEngine {
    fn render_template(template: &str, query: &str, node_outputs: &HashMap<String, String>) -> String {
        // 1. 替换 {query} → 用户原始输入
        // 2. 替换 {step:id} → 前序步骤输出
        // 3. 支持条件模板 {{#if condition}}...{{/if}}
    }
}
```

**参考文件**：
- `ai/agent/USAGE.md` → Prompt 模板写法, Step 字段参考, 工作流配置

---

### 5. 三层记忆体系（来自 agent3/agent4 doc）

**来源**：`ai/agent4/doc/08-three-layer-memory.md`

**原理**：工作记忆 (P⁺/P⁰/P⁻ 槽位) → 缓存记忆 (VectorDB + RAG) → 归档 (统计)。

**agent4 实现路径**：记忆系统已存在于 doc/ 中，需要实现到 `src/memory/`：

```
src/
├── memory/                       # 新建
│   ├── mod.rs
│   ├── working.rs                # L1: P⁺/P⁰/P⁻ 槽位竞争
│   ├── cache_rag.rs              # L2: VectorDB + RAG 激活
│   └── archive.rs                # L3: 归档持久化
```

**槽位竞争规则**（已设计，待实现）：
```rust
impl MemorySlot {
    fn insert_or_evict(&mut self, prompt: PromptTemplate) {
        // P⁺ 满(8) → 踢出 stability 最低的 → L2
        // P⁻ 满(6) → 踢出 stability 最高的 → L2
        // P⁰ 满(12) → 踢出 retrievability 最低的 → L2
    }
}
```

**参考文件**：
- `ai/agent4/doc/08-three-layer-memory.md` → 完整设计

---

### 6. Session 即 Git 分支（来自 agent2）

**来源**：`ai/agent2/docs/architecture.md` § "Session 如 Git 分支"

**原理**：每个用户 session 如同一 git 分支：fork 探索子方向，merge 沉淀成果。

**agent4 实现路径**：新增 session 管理模块：

```rust
// 新增 src/session/
struct Session {
    id: String,
    parent_id: Option<String>,    // 父 session (fork 来源)
    branch_name: String,
    flow_executions: Vec<String>, // 该分支上的所有执行 ID
    merged_into: Option<String>,  // merge 目标 session
}

impl SessionManager {
    async fn fork(&self, session_id: &str) -> String { /* 克隆当前 session 状态 */ }
    async fn merge(&self, source: &str, target: &str) { /* 合并执行记录 + FSRS 状态 */ }
}
```

---

### 7. 速度优先架构的完整 Phase Pipeline（来自 agent3）

**来源**：`ai/agent4/doc/00-core-architecture.md`, `ai/agent4/doc/02-fast-path.md`

**agent4 当前的 FlowEngine 执行模式**是**按层并行**，适合可视化 DAG。但缺少 agent3 设计的 **FAST/DEEP 双模式 + TimeBudget 硬时钟**。

**实现路径**：将 `TimeBudget` 集成到 FlowEngine 中：

```rust
// 新增 src/time_budget.rs
struct TimeBudget {
    start: Instant,
    mode: ExecutionMode,         // FAST(3s) / DEEP(30s)
    phase_times: HashMap<String, Duration>,
}

impl TimeBudget {
    fn direction_count(&self) -> usize {
        match self.remaining().as_millis() {
            0..=500     => 1,
            501..=2000  => 2,
            2001..=8000 => 3,
            _           => 4,
        }
    }

    /// 超时截断：取消慢调用，返回已有最佳结果
    fn abort_if_timeout(&self) -> bool {
        self.remaining() < Duration::from_millis(100)
    }
}
```

**参考文件**：
- `ai/agent4/doc/02-fast-path.md` → Phase 1a/1b 时间线
- `ai/agent4/doc/05-time-budget.md` → 硬时钟控制器
- `ai/agent4/doc/07-gpu-cpu-pipeline.md` → 流水线重叠

---

### 8. MCTS 增强（来自 agent4 现有 + MiroThinker 启发）

**来源**：`ai/agent4/src/mcts/tree.rs`, `ai/MiroThinker/` (interactive scaling)

agent4 已有 MCTS 树的基础实现，可以从 MiroThinker 的 "interactive scaling" 中吸收：

- **信任传播**：MCTS backpropagation 值与 FSRS retrievability 联动
- **探索-利用平衡**：UCT 公式中的 C 值由 FSRS direction_prior 动态调整
- **扩展门控**：子节点扩展条件由 FSRS `should_expand()` 决定

```rust
// 增强 MctsTree
impl MctsTree {
    /// FSRS 感知的 UCT 选择
    fn select_with_fsrs(&self, fsrs_prior: &EmaPriorTable) -> NodeId {
        // UCT = Q + C * sqrt(ln(N) / n)
        // C = fsrs_prior.uncertainty() * 1.5
    }
}
```

---

## 项目间借鉴关系总图

```
agent (neg.schedule)
├── 工作流步骤 + 模板变量 ─────────────→ agent4 FlowEngine
├── 标签路由 (tag-based routing) ─────→ agent4 Router 节点增强
└── 模型注册 + 并发槽位 ──────────────→ agent4 ModelRegistry

agent2
├── Phase 1b→1c 多方向+交叉讨论 ─────→ agent4 DebateNode
├── MCP 工具集成 ────────────────────→ agent4 search/ + McpTool
├── A* 调度器 + Slot 管理 ──────────→ agent4 routing/
├── Session 即 Git 分支 ─────────────→ agent4 session/
├── L0-L4 缓存级联 ──────────────────→ agent4 cache/ 增强
└── lcrop 开发方法论 ────────────────→ AGENTS.md

agent3
├── FAST/DEEP 双模式 (doc/) ────────→ agent4 TimeBudget
├── FSRS Oracle 预言机 ──────────────→ agent4 fsrs/state.rs
├── TimeBudget 硬时钟 ───────────────→ agent4 新增 time_budget.rs
├── GPU/CPU 流水线重叠 ──────────────→ agent4 PipelineExecutor
└── 意图归一化缓存 (L0.5) ───────────→ agent4 cache/ 增强

MiroThinker
├── 多智能体辩论框架 ─────────────────→ agent4 DebateNode
├── Interactive Scaling ─────────────→ agent4 MCTS + FSRS 联动
├── 轨迹收集/Trace ──────────────────→ agent4 ExecutionMetadata
└── Step-verifiable reasoning ───────→ agent4 SelfCheck 标注
```

---

## 待实现路线图

### S0: 基础增强（1 周）
- [ ] 增加 `TemplateEngine` 支持 `{query}` / `{step:id}`
- [ ] 增加 `visible` 字段控制中间步骤隐藏
- [ ] 实现 `TimeBudget` 硬时钟控制器

### S1: 多方向并行（1 周）
- [ ] 新增 `DebateNode` 节点类型（4 方向并行 + 交叉讨论）
- [ ] FSRS 实时收敛（方向权重 = α × S⁺ + (1-α) × EMA）
- [ ] 方向间 Early Term 机制

### S2: 工具集成（2 周）
- [ ] 新建 `search/` 模块（MCP 客户端）
- [ ] 新增 `McpTool` 节点类型
- [ ] L1.5 工具缓存

### S3: 记忆 + Session（1 周）
- [ ] 实现三层记忆体系
- [ ] Session fork/merge
- [ ] 提示词 P⁺/P⁰/P⁻ 生命周期

### S4: 调度优化（1 周）
- [ ] A* 调度器 + Slot 管理
- [ ] FSRS-感知的 MCTS 选择
- [ ] 冷启动优化（KNN 默认值 + 首次强制 DEEP）

---

## 开发原则

1. **先看别人怎么做** — 每个新功能前先查阅 `agent/`、`agent2/`、`agent3/`、`MiroThinker/` 中的实现
2. **模块化** — 每个新概念一个模块；禁止巨型文件（>500 行）
3. **FSRS 贯穿全流程** — 缓存、方向选择、节点扩展、提示词生命周期均由 FSRS 控制
4. **速度是默认，质量是选项** — FAST 路径覆盖 85% 请求，DEEP 需要显式 `--deep`
5. **先有 Python MVP，后有 Rust 固化** — 复杂逻辑先 Python 验证

---

## 文件结构

```
agent4/
├── Cargo.toml              # 依赖
├── README.md               # ← 本文档
├── AGENTS.md               # 开发方法论 + 代码规范
├── FSRS_speed_first_architecture.md  # 速度优先架构设计
├── config/                 # 配置文件
├── src/
│   ├── lib.rs              # crate root (库模式)
│   ├── config              # AppConfig (src/config/config.rs)
│   ├── error.rs            # Agent4Error
│   ├── flow/               # Flow 引擎 (DAG)
│   ├── cache/              # ngram + L0/L1 缓存
│   ├── fsrs/               # FSRS 状态管理
│   ├── mcts/               # MCTS 决策树
│   ├── models/             # ModelRegistry
│   ├── embed/              # Embedding registry
│   ├── api/                # HTTP handlers
│   ├── search/             # [待建] MCP 工具集成
│   ├── routing/            # [待建] A* 调度器
│   ├── memory/             # [待建] 三层记忆
│   └── session/            # [待建] Session 分支管理
├── doc/                    # 架构文档
├── skills/                 # AI assistant skills
├── static/                 # 前端静态文件
└── python/                 # Python MVP
```

---

## 参考文档

| 文件 | 内容 |
|------|------|
| `AGENTS.md` | 开发方法论（lcrop 质量循环）、代码规范、阶段选择表 |
| `FSRS_speed_first_architecture.md` | 速度优先架构全貌、FSRS 预言机、FAST/DEEP 时间线 |
| `doc/00-core-architecture.md` | 四层漏斗 + FSRS Oracle |
| `doc/01-fsrs-oracle.md` | FSRS 预言机详细设计 |
| `doc/02-fast-path.md` | FAST 路径时间线 + Phase 1a/1b |
| `doc/03-deep-path.md` | DEEP 路径 5 阶段全流程 |
| `doc/04-cache-optimization.md` | 六层缓存级联 |
| `doc/05-time-budget.md` | TimeBudget 硬时钟 |
| `doc/07-gpu-cpu-pipeline.md` | 双引擎流水线 |
| `doc/08-three-layer-memory.md` | 三层记忆体系 |
| `doc/09-roadmap.md` | 实现路线图 S0-S4 |
| `doc/10-fsrs-integration-plan.md` | FSRS 集成方案：从记忆算法到元认知引擎 |
| `doc/11-task-system-design.md` | 任务系统设计 |
| `doc/12-fsrs-cache-clustering.md` | 🆕 FSRS 缓存聚类：遗忘曲线驱动的分布对齐 |
| `doc/ERRATA-GUIDANCE.md` | 🔴 文档勘误（必读） |
| `doc/appendices/known-defects.md` | 已知缺陷 |
| `doc/appendices/old-arch-reference.md` | 质量优先架构参考 |

### 外部参考

| 项目 | 位置 | 可借鉴内容 |
|------|------|-----------|
| neg.schedule | `ai/agent/USAGE.md` | 工作流步骤、模板变量、标签路由 |
| agent2 | `ai/agent2/docs/architecture.md` | Phase 管道、MCP 工具、交叉讨论 |
| agent2 | `ai/agent2/crates/` | 模块化 crate 拆分、A* 调度器 |
| MiroThinker | `ai/MiroThinker/README.md` | 多智能体辩论、交互缩放 |
| langchain-rust | `crates.io` → `langchain-rust` | Chain invoke 模式（参考不引入） |
