# Flow 工作流

Flow 是 agent4 的核心抽象：一个由节点（Node）和边（Edge）组成的有向无环图（DAG），定义了从输入到输出的完整处理流水线。

---

## Flow 结构

```json
{
  "id": "my-flow",
  "name": "我的工作流",
  "description": "描述这个 Flow 做什么",
  "nodes": [ … ],
  "edges": [ … ],
  "metadata": { … }
}
```

### Node（节点）

每个节点有类型、位置、配置和可选的 FSRS 状态：

```json
{
  "id": "node_1",
  "type": "llm_call",
  "label": "LLM 回答",
  "position": { "x": 200, "y": 200 },
  "config": {
    "model_id": "local-llama",
    "temperature": 0.7,
    "max_tokens": 1024
  },
  "fsrs_state": null
}
```

### Edge（边）

边定义了节点间的数据流向：

```json
{
  "id": "e1",
  "source": "input_1",
  "target": "llm_1",
  "label": null,
  "condition": null
}
```

- `label`：边的显示标签
- `condition`：条件表达式（用于 Router 节点的分支）

---

## 执行模型

Flow 的执行采用拓扑排序 + 并行层策略：

1. **拓扑排序**：根据边的依赖关系确定节点执行顺序
2. **并行层**：无依赖关系的节点在同一层并行执行
3. **FSRS 跟踪**：每个节点独立维护 FSRS 状态（难度、稳定性、检索率）

---

## 管理 Flow

### 通过 Web UI

打开 `http://localhost:8080`，拖拽节点、连接边、配置参数。

### 通过 API

```bash
# 列出所有 Flow
curl http://localhost:8080/api/flows

# 创建 Flow
curl -X POST http://localhost:8080/api/flows \
  -H "Content-Type: application/json" \
  -d @my-flow.json

# 执行 Flow
curl -X POST http://localhost:8080/api/flows/{id}/execute \
  -H "Content-Type: application/json" \
  -d '{"input": "你的输入"}'
```

---

## 相关页面

- [节点类型](node-types.md) — 13 种节点详解
- [内置模板](templates.md) — 开箱即用的 4 个模板
