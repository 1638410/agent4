# MCP 工具集成：Phase 1b+ 能力网格

> **参考**：`agent2/docs/architecture.md` §Phase 1b+ MCP Capability Mesh
> **目标**：将外部工具（代码执行、搜索、文件操作）编织进方向分析，降低 Phase 1b→Phase 2 升级率。

---

## 〇、设计动机

本地小模型有三大短板，MCP 工具集成可逐项弥补：

| 短板 | 表现 | 工具解决方案 |
|------|------|------------|
| **知识缺口** | 训练数据过时，无法回答最新问题 | `web_search`（搜索） |
| **验证缺口** | 不能执行代码/查证事实 | `code_executor`, `sql_read` |
| **推理缺口** | 多步联表分析幻觉率高 | 多工具编排 + 模型消费结果 |

**编排模式**：Rust 侧统一编排工具调用决策，小模型只负责理解和推理。不依赖模型自主 Tool Calling（可靠性不足）。

---

## 一、MCP Server 发现与注册

启动时从 `config/mcp_servers.json` 加载，执行 `tools/list` 建立工具注册表：

```jsonc
// config/mcp_servers.json
{
  "servers": {
    "code-runner": {
      "type": "stdio",
      "cmd": "uvx", "args": ["mcp-server-code"],
      "enabled_tools": ["run_python", "run_shell"]
    },
    "web-search": {
      "type": "http", "transport": "streamable_http",
      "url": "http://searxng:8080/mcp",
      "enabled_tools": ["web_search", "news_search"]
    },
    "builtin": {
      "type": "builtin",
      "enabled_tools": ["web_search_fallback", "file_read", "file_write"]
    }
  }
}
```

**三种 server 类型**：

| 类型 | 传输 | 备注 |
|------|------|------|
| `stdio` | 子进程 stdin/stdout JSON-RPC | tokio child process |
| `http` | SSE / Streamable HTTP | 连接已有 MCP-over-HTTP 服务 |
| `builtin` | Rust 函数直调 | 零额外进程，快速通道 |

**注册表项格式**（内存存储）：

```
{ tool_id: "{server}.{name}",
  server_id, name, description,
  parameters: JSON Schema,
  embedding: desc 向量 (用于语义匹配),
  avg_latency, success_rate,
  builtin_handler: Option<ToolFn> }
```

---

## 二、方向与工具的语义匹配

每个工具的描述在注册时做 embedding。方向匹配时计算 cosine 相似度：

```
方向 "正确性 代码 执行 验证" × tool_embeddings:
  → code-runner.run_python  (cos=0.91) ✅
  → code-runner.lint        (cos=0.87) ✅
  → web-search.web_search   (cos=0.45) ✗
  → sqlite.read_query       (cos=0.12) ✗
```

- 阈值：`cos > 0.8` 视为相关
- 匹配结果持久化到方向配置
- 场景版本升级时重新匹配

---

## 三、方向级工具编排

同一方向依赖的工具并行调用；不同方向调同一工具只执行一次，结果共享：

```
Phase 1b 时序:
  t0: classify + search (并行)
  t1: tool matching (并行, 基于分类结果)
  t2: direction_1 (正确性) ── call code_runner ──┐
      direction_2 (性能)   ── call bench       ──┴── 并行
  t3: 所有 tool 返回 → 注入各自方向 prompt
  t4: 各方向 + tool 结果 → 本地推理 (并行, Early Term)
  t5: Self-Check → 终止 or Phase 2
```

**编排规则**：
- 同方向多个 tool → 并行调用
- 不同方向调同一 tool → 只调一次，结果共享
- 工具调用与搜索并行
- Early Term 增强：任一方向 confidence > 0.85 且其依赖的工具全部返回 → 终止

---

## 四、工具结果注入格式

每个工具返回结果 ≤ 80 tokens，结构化注入方向 prompt：

```json
{"tool": "code_runner.run_python", "status": "ok", "output": "stdout: 42\n"}
{"tool": "lint", "status": "ok", "output": "0 issues found"}
```

注入位置：方向 prompt 的 `## 外部工具结果` 段。

---

## 五、工具缓存 (C1.5)

对确定性工具调用结果做精确缓存。详见 `doc/04-cache-optimization.md` §六层级联表 C1.5。

| 工具类别 | 缓存 TTL | 理由 |
|----------|:-------:|------|
| `code_executor` | 10 min | 代码输出可复现 |
| `web_search` | 30 min | 搜索结果有时效性 |
| `db_read_query` | 5 min | 数据可能频繁变更 |
| `db_write_query` | 不缓存 | 写操作有副作用 |
| `file_read` | 1 min | 文件可能被外部修改 |
| `file_write` | 不缓存 | 副作用操作 |
| `lint / type_check` | 10 min | 代码不变则结果稳定 |

缓存键：`hash(tool_id + canonical_json(params))`

---

## 六、工具失败处理

| 场景 | 行为 |
|------|------|
| **超时** (3s) | 标记 `status: "timeout"`，继续分析 |
| **JSON-RPC error** | 标记 `status: "error", reason: "{message}"` |
| **连接断开** | 自动重连（SSE 内置重连机制） |
| **连续失败 3 次** | 从注册表剔除，异步重新注册 |
| **降级** | MCP server 不可用 → 有 builtin 回退走 builtin，无则标记 unavailable |

---

## 七、与 Stage-0 判定层的集成

```
Stage-0:
  ⑤ C1 语义缓存 (cos > 0.92) ── 命中 → 🟢 返回
  ⑥ C1.5 工具缓存 (hash 精确) ── 命中 → 🟢 返回  [本层]
  ⑦ FsrsOracle::predict() → 判断方向数 + 模式
  ⑧ direction_cap = min(FSRS推荐, TimeBudget硬限)
```

工具缓存在语义缓存之后、FSRS Oracle 判定之前执行，全部 <10ms 零推理。

---

## 八、代码位置

- **外部参考实现**: `ai/agent2/crates/search/` — MCP client (SSE / Streamable HTTP)
- **agent4 模块**: `src/search/` — [待建]，见 `doc/09-roadmap.md` Phase S3

---

## 九、与 agent4 架构的关系

| 架构层 | 集成点 |
|--------|--------|
| Stage-0 判定层 | C1.5 工具缓存查询（≤1ms） |
| Stage-1 预热层 | 预热搜索 + 工具匹配（异步） |
| Stage-2 生成层 | Phase 1b 方向推理 + 工具编排 |
| Task 系统 | Task→Subagent 的工具调用（`doc/11-task-system-design.md`） |
