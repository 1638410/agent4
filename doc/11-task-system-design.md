# Task 系统设计：Agent 从"工具"进化为"工程师"

> **状态**: 规划稿 — 基于 Claude Tasks 范式迁移 + agent4 现有 todo 工具集升级
> **参考**: [Claude Code Task System](https://www.zhihu.com/question/1982610825358360740/answer/1991770235267719739)
> **核心思想**: Todo 是线性列表，Task 是带依赖关系的 DAG（有向无环图）
> **范式跃迁**: Tool Agent (QA→Tool→Answer) → Project Agent (Project→Tasks→Agents→Execution)

---

## 〇、为什么 agent4 必须升级 Todo

agent4 当前提供了一套基础 todo 工具：

| 工具 | 功能 | 缺陷 |
|------|------|------|
| `todo_add` | 添加待办项 | 线性列表，无依赖关系 |
| `todo_list` | 列出待办 | 无状态追踪 |
| `todo_update` | 更新状态/优先级 | 无 blocker 管理 |
| `todo_remove` | 删除 | Session 结束即丢失 |
| `todo_clear_done` | 清除已完成 | 不可跨 Session 共享 |

这套工具在短任务场景下足够工作，但随着 agent4 具备以下能力后就不够了：

- ✅ 长时间自主运行（已有时钟控制器 `TimeBudget`）
- ✅ 复杂项目处理（已有 DAG 拓扑排序 `topological_layers()`）
- ⚠️ 跨 Session / 跨 Subagent 协作（`spawn_subagent` 工具 **待实现**，设计已纳入 §3.3）
- ❌ **但缺少项目级任务管理来协调这些能力**

---

## 一、Task 数据模型（新增 `src/task/` 模块）

### 1.1 核心结构

```rust
/// 项目级任务节点 — 替代旧的线性 Todo
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    /// 唯一标识
    pub id: String,
    /// 任务描述（由 Agent 或用户填写）
    pub description: String,
    /// 依赖任务 ID 列表（前置条件）
    pub dependencies: Vec<String>,
    /// 阻塞项（当前无法推进的原因）
    pub blockers: Vec<Blocker>,
    /// 当前状态
    pub status: TaskStatus,
    /// 优先级 (0-9, 0=最高)
    pub priority: u8,
    /// 分配给哪个 Agent/Subagent（None = 未分配）
    pub assigned_to: Option<String>,
    /// FSRS 预估难度 (1.0-10.0)
    pub estimated_difficulty: f32,
    /// TimeBudget 预估耗时 (毫秒)
    pub estimated_ms: u64,
    /// 创建/更新/完成时间戳
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
    /// 扩展元数据（用于未来扩展）
    pub metadata: HashMap<String, serde_json::Value>,
}

/// 阻塞项
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Blocker {
    /// 阻塞原因描述
    pub reason: String,
    /// 阻塞类型
    pub kind: BlockerKind,
    /// 解决此阻塞需要的条件
    pub unblock_condition: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum BlockerKind {
    /// 等待前置任务完成
    WaitingOnDependency,
    /// 需要外部信息/确认
    AwaitingInput,
    /// 资源不足（如模型不可用）
    ResourceConstraint,
    /// 技术障碍
    TechnicalBlock,
    /// 其他
    Other,
}

/// 任务状态
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    /// 等待依赖完成
    Pending,
    /// 依赖已满足，等待调度
    Ready,
    /// 正在执行
    Active,
    /// 已完成
    Completed,
    /// 失败/出错
    Failed,
    /// 已阻塞（有 blocker）
    Blocked,
    /// 已取消
    Cancelled,
}

/// Task List — 项目级别的任务集合
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskList {
    /// 项目唯一标识
    pub project_id: String,
    /// 项目名称
    pub project_name: String,
    /// 所有任务 (DAG 节点)
    pub tasks: HashMap<String, Task>,
    /// 任务执行顺序（由依赖解析引擎生成）
    pub execution_order: Vec<String>,
    /// 元数据
    pub metadata: TaskListMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskListMetadata {
    pub created_at: String,
    pub updated_at: String,
    pub total_tasks: u32,
    pub completed_tasks: u32,
    pub active_tasks: u32,
    pub blocked_tasks: u32,
}
```

### 1.2 DAG 示例

```yaml
Project: "构建 REST API 服务"
Tasks:
  Task A: "设计数据库 Schema"           # 状态: completed
  Task B: "实现 CRUD API 层"           # 状态: active, depends_on: [A]
  Task C: "编写单元测试"                # 状态: pending, depends_on: [B]
  Task D: "前端集成"                    # 状态: pending, depends_on: [B]
  Task E: "部署到 staging"             # 状态: pending, depends_on: [C, D]

执行顺序: A → B → [C, D] → E
```

---

## 二、Task 与 agent4 现有资产的映射

agent4 的现有代码已经为 Task 系统准备了大量基础设施：

| agent4 现有资产 | Task 系统中的作用 | 文件位置 |
|----------------|-----------------|---------|
| `Flow`（DAG 结构） | TaskList 的底层数据结构 | `flow/types.rs` |
| `nodes` + `edges` | Task 节点 + 依赖边 | `flow/types.rs` |
| `topological_layers()` | 依赖解析 → 执行顺序生成 | `flow/types.rs` |
| `FlowEngine::execute_flow()` | 多节点并行执行引擎 | `flow/engine.rs` |
| `spawn_subagent` 工具 | Agent 分配（Task→Subagent） | 运行时（**待实现**） |
| `FsrsOracle` | 预测任务难度 D_task | `fsrs/oracle.rs` |
| `TimeBudget` | 任务截止时间管理 | `time_budget.rs` |
| `MctsTree` | 任务路径规划 | `mcts/tree.rs` |
| `todo_*` 工具集 | 基础 todo（需升级） | 运行时 |

### 2.1 映射示意图

```
Task 系统                    agent4 现有资产
─────────                   ────────────────
TaskList.project_id     ←   Flow.id
TaskList.tasks[]        ←   Flow.nodes[] (扩展)
Task.dependencies[]     ←   Flow.edges[].source→target
Task.status             ←   新增
Task.blockers           ←   新增
execution_order         ←   Flow.topological_layers()
Task→Subagent分配       ←   spawn_subagent (**待实现**)
D_task 预测             ←   FsrsOracle.estimate_difficulty_knn()
截止时间                ←   TimeBudget.deadline()
路径规划                ←   MctsTree.best_path()
```

---

## 三、Task 系统的核心能力

### 3.1 依赖驱动的执行引擎

复用已有的 `Flow::topological_layers()` 算法，但加上状态门控：

```rust
impl TaskList {
    /// 计算当前可执行的任务（所有依赖已完成且未阻塞）
    pub fn ready_tasks(&self) -> Vec<&Task> {
        self.tasks.values().filter(|t| {
            t.status == TaskStatus::Ready
                && t.blockers.is_empty()
                && t.dependencies.iter().all(|dep_id| {
                    self.tasks.get(dep_id)
                        .map(|dep| dep.status == TaskStatus::Completed)
                        .unwrap_or(false)
                })
        }).collect()
    }

    /// 自动推进状态：当依赖完成后，将依赖任务设为 Ready
    pub fn on_task_completed(&mut self, task_id: &str) {
        if let Some(task) = self.tasks.get_mut(task_id) {
            task.status = TaskStatus::Completed;
            task.completed_at = Some(chrono::Utc::now().to_rfc3339());
        }
        // 检查所有依赖于 task_id 的任务
        let dependents: Vec<String> = self.tasks.iter()
            .filter(|(_, t)| t.dependencies.contains(&task_id.to_string()))
            .map(|(id, _)| id.clone())
            .collect();

        for dep_id in dependents {
            if let Some(dep) = self.tasks.get_mut(&dep_id) {
                if dep.status == TaskStatus::Pending {
                    dep.status = TaskStatus::Ready;
                }
            }
        }
        self.update_metadata();
    }
}
```

### 3.2 跨 Session 持久化

Task 列表应持久化到文件系统，实现：

- **Session 1** `task_add "build schema"` → 写入 `~/.agent4/tasks/project_xxx.json`
- **Session 2** `task_list` → 从文件读取，看到 Session 1 创建的任务
- **任一 Session** 更新任务状态 → 广播到所有 Session

```rust
impl TaskList {
    /// 持久化到文件
    pub fn save(&self, path: &str) -> Result<()> {
        let content = serde_json::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }

    /// 从文件加载
    pub fn load(path: &str) -> Result<Self> {
        let content = std::fs::read_to_string(path)?;
        let list = serde_json::from_str(&content)?;
        Ok(list)
    }
}
```

**路径设计**：`~/.agent4/tasks/<project_id>.json`

- 一个项目一个文件
- 通过环境变量 `AGENT4_TASK_LIST_ID=groceries` 绑定（参考 Claude Code 的方式）
- 启动时加载，退出时自动保存

### 3.3 多 Agent 编排（Task → Subagent）

结合 `spawn_subagent` 工具，Main Agent 可以将不同 Task 分配给不同的 Subagent：

```rust
/// 任务分配器
pub struct TaskOrchestrator {
    task_list: TaskList,
    subagent_pool: Vec<SubagentHandle>,
}

impl TaskOrchestrator {
    /// 找出可执行的任务，分配给空闲 Subagent
    pub async fn dispatch_ready_tasks(&mut self) -> Result<Vec<TaskAssignment>> {
        let ready = self.task_list.ready_tasks();
        let mut assignments = Vec::new();

        for task in ready {
            // 找空闲 Subagent
            if let Some(subagent) = self.find_idle_subagent() {
                let assignment = TaskAssignment {
                    task_id: task.id.clone(),
                    subagent_id: subagent.id.clone(),
                    // 用 FSRS 预测的任务难度
                    estimated_difficulty: task.estimated_difficulty,
                    // TimeBudget 截止时间
                    deadline: self.compute_deadline(task),
                };
                assignments.push(assignment);

                // 标记为 Active
                if let Some(t) = self.task_list.tasks.get_mut(&task.id) {
                    t.status = TaskStatus::Active;
                    t.assigned_to = Some(subagent.id.clone());
                }
            } else {
                // 无空闲 Subagent → 加入等待队列
                break;
            }
        }
        Ok(assignments)
    }
}
```

**编排模式**：

```
Main Agent
  ├── → Subagent A: "实现数据库 Schema"  (Task 1)
  ├── → Subagent B: "实现 API 层"        (Task 2, 等待 Task 1)
  │
  Task 1 完成 → 自动将 Task 2 设为 Ready
  │
  ├── → Subagent A: "实现 API 层"        (Task 2, 已就绪)
  └── → Subagent C: "编写迁移脚本"       (Task 3, 依赖 Task 1)
```

### 3.4 FSRS 整合：预测任务难度

FSRS Oracle 的 `estimate_difficulty_knn()` 可以直接用于预测任务的 D_task：

```rust
impl Task {
    /// 使用 FSRS 预测任务难度
    pub fn predict_difficulty(&mut self, fsrs: &FsrsOracle) {
        // 用任务描述的 embedding 做 KNN 查询
        let emb = self.compute_embedding();  // 用 model_registry.embed()
        self.estimated_difficulty = fsrs.estimate_difficulty_knn(&emb, 5);

        // 根据难度映射到 TimeBudget 模式
        self.estimated_ms = match self.estimated_difficulty as i32 {
            d if d < 3 => 500,      // ≤500ms → 简单任务
            d if d < 5 => 2_000,    // ≤2s   → 中等
            d if d < 7 => 8_000,    // ≤8s   → 复杂
            _          => 30_000,   // ≤30s  → 深度任务
        };
    }
}
```

### 3.5 执行轨迹 (Execution Trail) — 建立"过程记忆"

> **核心理念**: Agent 不能只靠 prompt 里的上下文，而需主动记录每一步的输入、输出、状态和决策依据。
> 参考: [长程任务智能体框架](https://arxiv.org/abs/2601.03204) — InfiAgent

每次工具调用后，自动记录执行步：

```rust
/// 单个执行步的完整记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionStep {
    /// 步骤序号（从 1 开始）
    pub step_id: u32,
    /// 对应的 Task ID
    pub task_id: String,
    /// 操作类型
    pub operation: OperationType,
    /// 输入参数（序列化后的快照）
    pub input_params: serde_json::Value,
    /// 输出结果摘要（不是全量，只保留 shape/type/sample）
    pub output_summary: OutputSummary,
    /// 执行状态
    pub status: StepStatus,
    /// 决策依据（为什么这么做）
    pub decision_rationale: String,
    /// 耗时
    pub latency_ms: u64,
    /// 时间戳
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputSummary {
    /// 结果类型 (DataFrame, Chart, Text, FileList...)
    pub result_type: String,
    /// 结构摘要 (如 DataFrame: "rows=1500, cols=12")
    pub shape_info: String,
    /// 采样数据 (前 3 行，用于后续步骤理解结构)
    pub sample_data: serde_json::Value,
    /// 存储的 artifact ID（用于后续步骤引用）
    pub artifact_id: Option<String>,
}
```

**Trail 的三大用途**：

1. **后续步骤直接引用 artifact ID，而非重新生成**
   ```
   Step 5: 计算同比 → artifact_id: step_5_df
   Step 6: "用 step_5_df 画折线图" ← 直接引用，不等也不需要重新跑 Step 5
   ```
2. **人工审查**：完整 trail 可导出为 JSON，供调试和审计
3. **断点恢复**：即使 Session 重启，从 trail 中读取上次完成的步骤 ID，继续执行

### 3.6 外部化执行上下文 (External Execution Context)

> **核心理念**: 把"记忆"从模型内部迁移到外部存储，避免重复计算和上下文爆炸。

```rust
/// 执行上下文 — 独立于 Agent 上下文窗口的外部状态存储
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionContext {
    /// 项目 ID
    pub project_id: String,
    /// 当前进度 (如 "已完成 7/32 步")
    pub progress: ExecutionProgress,
    /// 缓存中间产物（artifact ID → 元数据）
    pub artifact_cache: HashMap<String, ArtifactMeta>,
    /// 执行日志 (最近 N 步的完整记录)
    pub recent_steps: Vec<ExecutionStep>,
    /// 全局状态快照（每隔 10 步更新一次）
    pub state_snapshot: Option<StateSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactMeta {
    pub artifact_id: String,
    pub artifact_type: String,
    pub storage_path: String,        // 实际文件路径
    pub created_by_step: u32,
    pub size_bytes: u64,
    pub checksum: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateSnapshot {
    /// 当前快照对应的步骤
    pub at_step: u32,
    /// 已完成的所有 artifact 列表
    pub completed_artifacts: Vec<String>,
    /// 当前的工作文件列表
    pub working_files: Vec<String>,
    /// 全局变量/指标汇总 (如 total_revenue, avg_yoy)
    pub key_metrics: HashMap<String, f64>,
}
```

**存储方案（轻→重）**：

| 方案 | 适用场景 | agent4 映射 |
|------|---------|-----------|
| **SQLite** | 单次会话，< 1000 步 | `TaskList::save()` 转为 SQLite 表 |
| **JSON 文件** | 简单持久化 | 当前 `~/.agent4/tasks/*.json` |
| **NgramCache** | 语义检索之前的步骤 | `cache/ngram.rs` → 按 artifact_id 索引 |
| **VectorDB + 元数据** | 大规模，需语义检索 | 远期（用已有 `embed/` 模块） |

**关键原则（来自 InfiAgent）**：

> "Files are everything. All outputs saved to file system. Agent only retains last 10 actions + current state snapshot."

每隔 10 步更新一次 `StateSnapshot`，Agent 只需要看：
- 当前 10 步的 trail
- 最新的 StateSnapshot
- 不需要完整历史 → 不会上下文溢出

### 3.7 分层验证与回滚 (Error Containment)

> **核心理念**: 超长任务必须容忍局部错误，而非"一错全崩"。

```rust
/// 每个步骤的验证规则
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepValidation {
    /// Schema 检查 (字段是否存在、类型是否正确)
    pub schema_rules: Vec<SchemaRule>,
    /// 数值范围检查
    pub range_rules: Vec<RangeRule>,
    /// 失败时的行为
    pub on_failure: FailureAction,
    /// 最大重试次数
    pub max_retries: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FailureAction {
    /// 重试 (使用相同参数)
    Retry,
    /// 降级策略 (使用默认值填充)
    Degrade { default_value: serde_json::Value },
    /// 请求人工确认 (HITL)
    AskHuman { prompt: String },
    /// 跳过此步，标记为 Skipped
    Skip,
}

/// 版本化快照 — 支持回退
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionedSnapshot {
    pub snapshot_id: String,
    pub at_step: u32,
    pub timestamp: String,
    /// 完整的 ExecutionContext 状态
    pub context: ExecutionContext,
}

impl TaskList {
    /// 在某步失败后，回退到最近的有效快照
    pub fn rollback_to(&mut self, step_id: u32) -> Result<()> {
        let snapshot = self.find_nearest_snapshot(step_id)?;
        self.restore_context(&snapshot.context)?;
        // 标记 step_id 之后的所有步骤为 Pending
        self.tasks.values_mut()
            .filter(|t| t.estimated_difficulty > 0.0)  // task filtering...
            .for_each(|t| t.status = TaskStatus::Pending);
        Ok(())
    }

    /// HITL: 高风险步骤自动暂停
    pub async fn hitl_check(&self, step: &ExecutionStep) -> bool {
        if step.task_id.contains("final_report") || 
           step.task_id.contains("production_deploy") {
            // 高风险 → 暂停，请求人工确认
            return self.request_user_confirmation(step).await;
        }
        true  // 低风险 → 自动继续
    }
}
```

**验证层级**：

```
Level 1: Schema 验证 (自动)
  ├─ 字段存在性检查
  ├─ 类型检查 (int vs float, str vs datetime)
  └─ 非空率检查 (null_rate < threshold)

Level 2: 范围验证 (自动)
  ├─ 数值范围 (revenue > 0, rate ∈ [0, 1])
  ├─ 行数范围 (100 < rows < 10000)
  └─ 唯一性检查 (product_id 无重复)

Level 3: 人工验证 (HITL)
  └─ 对高风险步骤 (最终报告/生产部署) 自动暂停
```

---

## 四、API 设计（新增工具集）

### 4.1 Task 管理工具（替换旧的 todo_*）

| 新工具 | 替代 | 功能增强 |
|--------|------|---------|
| `task_create` | `todo_add` | 支持 `depends_on` 依赖声明 |
| `task_list` | `todo_list` | 支持按状态/依赖/Agent 过滤 |
| `task_update` | `todo_update` | 支持状态自动传播 (依赖链) |
| `task_block` | 新增 | 添加 blocker，状态→Blocked |
| `task_unblock` | 新增 | 解决 blocker，条件自动判断 |
| `task_assign` | 新增 | 分配到特定 Agent/Subagent |
| `task_remove` | `todo_remove` | 级联删除依赖 |
| `task_project_bind` | 新增 | 绑定到环境变量 `AGENT4_TASK_LIST_ID` |

### 4.2 REST API 扩展

在现有 `/api/flows/*` 路由基础上新增：

```
# Task 项目管理
GET    /api/task/projects          — 列出所有项目
POST   /api/task/projects          — 创建新项目
GET    /api/task/projects/:id      — 获取项目详情 + 所有任务

# Task CRUD
GET    /api/task/projects/:id/tasks           — 列出任务（支持 filter）
POST   /api/task/projects/:id/tasks           — 创建任务
PATCH  /api/task/projects/:id/tasks/:task     — 更新任务状态/blocker
DELETE /api/task/projects/:id/tasks/:task     — 删除任务

# 自动化
POST   /api/task/projects/:id/dispatch        — 触发 Ready 任务分发
POST   /api/task/projects/:id/plan            — 用 FSRS + MCTS 规划最优路径
```

---

## 五、与现有系统集成

### 5.1 执行流程

```
用户 (或 Main Agent): "构建数据库 Schema"
  │
  ▼
task_create("构建数据库 Schema")
  │
  ▼ (可选) FSRS 难度预测
FsrsOracle.estimate_difficulty_knn(emb) → D_task=4.2 → estimated_ms=2000
  │
  ▼
Main Agent: task_assign("构建数据库 Schema", subagent="sub_a")
  │
  ▼
spawn_subagent("sub_a", "构建数据库 Schema")
  │
  ▼ Task 完成
task_update("构建数据库 Schema", status="completed")
  │
  ▼ 自动传播
TaskList.on_task_completed("构建数据库 Schema")
  → 依赖此 Task 的其他 Task 从 Pending → Ready
  → 新的 ready_tasks() 可供调度
```

### 5.2 与 FlowEngine 的映射

Task 系统在概念上是 Flow 的**运行时实例**：

| 设计时 | 运行时 |
|--------|--------|
| `Flow` (DAG 模板) | `TaskList` (执行实例) |
| `FlowNode` (节点定义) | `Task` (节点状态) |
| `FlowEdge` (边定义) | `dependencies` (运行时依赖) |
| `topological_layers()` | `ready_tasks()` + `execution_order` |
| `FlowEngine::execute_flow()` | `TaskOrchestrator::dispatch()` |

**也就是说**：如果用户通过 GUI 拖拽了一个 Flow，它本质上就是一个 TaskList 的模板。Task 系统是 Flow 在 Agent 自主执行场景下的**文本化/API 化对应物**。

---

## 六、实施路线图

### Phase 1: 数据结构（~150 行 Rust）

```
新增 src/task/
├── mod.rs         — pub mod 声明
├── types.rs       — Task, TaskList, Blocker, TaskStatus 定义
└── engine.rs      — ready_tasks(), on_task_completed(), save/load
```

**产出**: 纯数据层，可作为新的 `task_*` 工具的后端

### Phase 2: 工具层（~80 行）

| 工具 | 后端调用 |
|------|---------|
| `task_create` | `TaskList::add_task()` + `save()` |
| `task_list` | `TaskList::load()` → filter |
| `task_update` | `TaskList::on_task_completed()` + `save()` |
| `task_block` | 更新 `blockers` 字段 + `save()` |

**产出**: 可替换当前 `todo_*` 工具集，支持跨 Session 持久化

### Phase 3: 依赖解析（~60 行）

- 复用 `Flow::topological_layers()` 逻辑
- 增加状态门控（只取 Ready 状态的）
- 自动状态传播（依赖完成 → 下游 Ready）

**产出**: 依赖驱动的自动执行链

### Phase 4: FSRS + TimeBudget 集成（~80 行）

- 任务创建时调 `FsrsOracle.estimate_difficulty_knn()` → `estimated_difficulty`
- 用 `TimeBudget` 计算截止时间 → `estimated_ms`
- 难任务自动拆分为多个子 Task（结合 MCTS）

**产出**: 智能预测 + 截止时间管理

### Phase 5: 多 Agent 编排（~100 行）

- `TaskOrchestrator` 与 `spawn_subagent` 集成
- 自动将 Ready Task 分配给空闲 Subagent
- 收集 Subagent 结果，回写 Task 状态

**产出**: Main Agent 自动分解项目 → 分配子任务 → 汇总结果

---

## 七、与其他组件的交叉引用

| 组件 | 集成方式 | 参考文档 |
|------|---------|---------|
| FSRS Oracle | 预测 Task 难度 D_task | `doc/01-fsrs-oracle.md` |
| TimeBudget | 管理 Task 截止时间 | `doc/05-time-budget.md` |
| FlowEngine | 作为 Task 的 DAG 执行后端 | `src/flow/engine.rs` |
| MCTS Tree | 规划 Task 最优执行路径 | `src/mcts/tree.rs` |
| AppState | 全局持有 TaskList | `src/config.rs` |
| spawn_subagent | 分配 Task 到子 Agent | 运行时工具 |
| todo_* 工具 | 升级替换 | 当前 is 文件 |

---

## 八、行业对比

| 系统 | 定位 | 与 agent4 的关系 |
|------|------|----------------|
| **Claude Task** （本文参考） | Agent 原生项目管理 | 最直接的范式参考 |
| **LangGraph** | State Graph 编排 | Task 的执行引擎可借鉴其 state machine |
| **Airflow** | Workflow DAG 调度 | `topological_layers()` 已在 `flow/types.rs` 中实现 |
| **InfiAgent** （arxiv 2601.03204） | 长程任务智能体框架 | Task 的 `judge` 回环机制可参考 |
| **Jira** | 人工任务管理 | Task 的结构化字段设计（blocker, assignee） |
| **OpenAI Swarm** | 多 Agent 路由 | Task→Agent 分配策略可参考 |

---

## 九、总结

```
项目 → 分解为 Task DAG → FSRS 预测难度 → TimeBudget 设截止
       → 自动解析依赖顺序 → 分配到 Subagent → 执行
       → Judge 验证 → 更新状态 → 传播到下游 → 完成
```

Task 系统的本质是给 agent4 装上**项目管理器**，让它能：

1. **把复杂项目分解为可执行的 DAG**（用 `topological_layers()`）
2. **智能预测每个任务的难度和耗时**（用 `FsrsOracle` + `TimeBudget`）
3. **自动调度 Subagent 并行执行**（用 `spawn_subagent`）
4. **跨 Session 保持状态**（用文件持久化）
5. **Judge 确保每个 Task 质量达标**（用微自评 cycle）

这是 agent4 从 **"能回答问题"的工具** 跃迁到 **"能管理项目"的工程师** 最关键的基础设施。
