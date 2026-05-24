# 节点类型

agent4 支持 13 种节点类型，覆盖从输入到输出的完整数据处理流水线。

---

## 基础节点

### Input — 输入

接收用户输入，Flow 的起点。

```json
{
  "id": "input_1",
  "type": "input",
  "label": "用户输入",
  "config": {}
}
```

### Output — 输出

将结果返回给用户，Flow 的终点。

```json
{
  "id": "output_1",
  "type": "output",
  "label": "返回结果",
  "config": {}
}
```

---

## 模型节点

### LlmCall — 模型调用

调用 LLM 进行对话生成。

```json
{
  "id": "llm_1",
  "type": "llm_call",
  "label": "LLM 回答",
  "config": {
    "model_id": "local-llama",
    "system_prompt": "你是一个有帮助的助手",
    "temperature": 0.7,
    "max_tokens": 1024
  }
}
```

| 配置项 | 类型 | 说明 |
|:-------|:----:|:-----|
| `model_id` | string | 模型 ID（对应 config 中注册的模型） |
| `system_prompt` | string? | 系统提示词 |
| `temperature` | f32 | 采样温度（0-1） |
| `max_tokens` | u32 | 最大输出 token 数 |

### Embedding — 嵌入计算

计算文本的向量嵌入。

```json
{
  "id": "embed_1",
  "type": "embedding",
  "label": "文本嵌入",
  "config": {
    "model_id": "embed-model"
  }
}
```

### Rerank — 重排序

对文档列表进行相关性重排序。

```json
{
  "id": "rerank_1",
  "type": "rerank",
  "label": "重排序",
  "config": {
    "model_id": "rerank-model",
    "top_n": 5
  }
}
```

---

## 控制流节点

### Router — 条件路由

根据条件将数据分流到不同分支。

```json
{
  "id": "router_1",
  "type": "router",
  "label": "意图路由",
  "config": {
    "conditions": [
      { "key": "scenario", "op": "eq", "value": "code" }
    ]
  }
}
```

### Parallel — 并行标记

标记并行执行区域。连接此节点的多个下游节点将同时执行。

```json
{
  "id": "parallel_1",
  "type": "parallel",
  "label": "并行分支"
}
```

### Merge — 合并

合并多个上游节点的输出。

```json
{
  "id": "merge_1",
  "type": "merge",
  "label": "合并结果"
}
```

---

## 数据处理节点

### Cache — 缓存

检查 ngram 缓存，命中直接返回，未命中透传。

```json
{
  "id": "cache_1",
  "type": "cache",
  "label": "缓存检查",
  "config": {
    "cache_ttl": 300
  }
}
```

| 配置项 | 类型 | 说明 |
|:-------|:----:|:-----|
| `cache_ttl` | u64 | 缓存有效期（秒） |

### Transformer — 数据变换

基于模板对数据进行变换。

```json
{
  "id": "trans_1",
  "type": "transformer",
  "label": "格式转换",
  "config": {
    "template": "请将以下内容总结为 3 个要点：\n{input}"
  }
}
```

支持模板变量：
- `{input}` — 上游节点的输出
- `{query}` — 用户原始输入
- `{step:node_id}` — 指定节点的输出

---

## 高级节点

### MctsNode — MCTS 搜索

蒙特卡洛树搜索扩展点，用于多步推理的决策分支。

```json
{
  "id": "mcts_1",
  "type": "mcts_node",
  "label": "决策搜索",
  "config": {
    "max_rollouts": 20,
    "max_depth": 5
  }
}
```

### FsrsGrow — FSRS 自生长

FSRS 自生长节点，根据检索率和难度动态调整提示词和参数。

```json
{
  "id": "fsrs_1",
  "type": "fsrs_grow",
  "label": "自适应节点",
  "config": {}
}
```

---

## 节点类型速查

| 类型 | 分类 | 说明 |
|:-----|:----:|:-----|
| `input` | 基础 | 接收用户输入 |
| `output` | 基础 | 返回结果 |
| `llm_call` | 模型 | LLM 对话生成 |
| `embedding` | 模型 | 文本向量嵌入 |
| `rerank` | 模型 | 文档重排序 |
| `cache` | 数据 | Ngram 缓存查询 |
| `router` | 控制 | 条件分支路由 |
| `parallel` | 控制 | 并行执行标记 |
| `merge` | 控制 | 多路合并 |
| `transformer` | 数据 | 模板变换 |
| `mcts_node` | 高级 | MCTS 搜索扩展 |
| `fsrs_grow` | 高级 | FSRS 自适应 |
